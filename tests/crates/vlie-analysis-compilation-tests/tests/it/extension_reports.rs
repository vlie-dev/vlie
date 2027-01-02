// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a processor plugin's reports land in a Java file: at the annotation
//! or the declaration a report names, and at each use of a name the plugin
//! asked about.
//!
//! A source marks the ranges it expects with `⟦` and `⟧`.

use std::collections::BTreeSet;
use std::sync::Arc;

use vlie_analysis_compilation::extensions::ExtensionFailedCheck;
use vlie_analysis_semantic_context::semantic::run_semantic_checks;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_extension_abi::{Fact, PluginFailure, PluginOutput};
use vlie_extension_starlark::{ExtensionOrigin, ExtensionSource, StarlarkHost};
use vlie_parse_queries::positioning::significant_range;
use vlie_salsa::SourceFile;
use vlie_test_mocks::MockExtensionHost;

use crate::extensions::{extension_info, report};
use crate::project::{Project, described};

const FILE: &str = "app/main/C.java";

/// The plugin `id`, which answers for each class with an `@q.Gen` annotation
/// what `body`, the lines of its `members(cls)`, returns.
fn plugin(id: &str, body: &str) -> ExtensionSource {
    let manifest = format!(
        "[extension]\nid = \"{id}\"\nversion = \"0.1.0\"\napi = \">=1.0, <2.0\"\n\
         kinds = [\"plugin\"]\n\n[plugin]\nentry = \"{id}.star\"\n\n[enable]\nalways = true\n"
    );
    let entry = format!(
        "def _members(cls):\n    {body}\n\n\
         PLUGIN = plugin(annotations = [\"q.Gen\"], members = _members)\n"
    );
    ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: Arc::from(manifest),
        entry: Arc::from(entry),
    }
}

/// The one file `text` in a workspace with `plugins`.
fn project(text: &str, plugins: &[ExtensionSource]) -> Project {
    let mut project = Project::new(&[(FILE, text)]);
    let mut host = StarlarkHost::default();
    for plugin in plugins {
        host.load_source(plugin).unwrap();
    }
    let db = project.db.db_mut();
    db.set_extension_host(Arc::new(host), BTreeSet::new(), BTreeSet::new());
    project
}

fn check(project: &Project) -> Vec<Diagnostic> {
    let file: SourceFile = project.file(FILE);
    run_semantic_checks(project.db.db(), file, &[Box::new(ExtensionFailedCheck)]).to_vec()
}

/// `marked` without its marks, and the ranges they enclose.
fn unmarked(marked: &str) -> (String, Vec<(usize, usize)>) {
    let mut text = String::new();
    let mut ranges = Vec::new();
    for (index, part) in marked.split('⟦').enumerate() {
        let Some((inside, rest)) = part.split_once('⟧') else {
            assert_eq!(index, 0, "an open mark: {marked}");
            text.push_str(part);
            continue;
        };
        ranges.push((text.len(), text.len() + inside.len()));
        text.push_str(inside);
        text.push_str(rest);
    }
    (text, ranges)
}

/// Asserts that a plugin that returns `facts` reports `expected` at each
/// range `marked` marks and nothing else.
#[track_caller]
fn expect(facts: &str, marked: &str, expected: &str) {
    let (text, ranges) = unmarked(marked);
    let project = project(&text, &[plugin("plug", &format!("return [{facts}]"))]);
    // The driver shows a range without the space before its first token.
    let root = vlie_parse_queries::queries::full_cst(project.db.db(), project.file(FILE)).cst();
    let mut found: Vec<_> = check(&project)
        .iter()
        .map(|d| {
            let shown = significant_range(&root, d.range);
            ((shown.start().into(), shown.end().into()), described(d))
        })
        .collect();
    found.sort();
    let expected: Vec<_> = ranges
        .into_iter()
        .map(|range| (range, expected.to_owned()))
        .collect();
    assert_eq!(found, expected, "{facts} on {marked}");
}

/// REQ-1487: a report is at the annotation it names, or at the name of the
/// field it is about, as javac places a processor's message. One about a
/// class that names no annotation is at the class's modifiers.
#[test]
fn a_report_is_at_the_annotation_or_declaration_it_names() {
    let error = "ExtensionError(plug, said)";
    for (facts, marked) in [
        ("report('said')", "⟦@q.Gen public⟧ class C {}"),
        ("report('said')", "⟦@q.Gen⟧ class C {}"),
        (
            "report('said', annotation = 'q.Gen')",
            "⟦@q.Gen⟧ public class C {}",
        ),
        (
            "report('said', annotation = 'q.Gen')",
            "@Deprecated ⟦@q.Gen(1)⟧ public class C {}",
        ),
        (
            "report('said', cause = 'f')",
            "@q.Gen class C { private final int e = 1, ⟦f⟧ = 2; }",
        ),
        (
            "report('said', cause = 'f')",
            "@q.Gen class C { private int ⟦f⟧; int g; }",
        ),
        (
            "report('said', cause = 'f')",
            "@q.Gen class C { int e; int ⟦f⟧, g; }",
        ),
        (
            "report('said', cause = 'f')",
            "@q.Gen class C { int ⟦f⟧[] = {}; }",
        ),
        (
            "report('said', cause = 'f', annotation = 'q.Mark')",
            "@q.Gen class C { ⟦@q.Mark⟧ int f; @q.Mark int g; }",
        ),
    ] {
        expect(facts, marked, error);
    }
}

/// REQ-1487, REQ-1488: a cause that is a record component puts the report at
/// that component's name, or at the annotation of its own that it names, as
/// javac places a message about the component's element.
#[test]
fn a_report_about_a_record_component_is_at_that_component() {
    let error = "ExtensionError(plug, said)";
    for (facts, marked) in [
        (
            "report('said', cause = 'b')",
            "@q.Gen record C(int a, @q.Mark int ⟦b⟧) {}",
        ),
        ("report('said', cause = 'a')", "@q.Gen record C(int ⟦a⟧) {}"),
        (
            "report('said', cause = 'a', annotation = 'q.Mark')",
            "@q.Gen record C(⟦@q.Mark⟧ int a, @q.Mark int b) {}",
        ),
        (
            "report('said', cause = 'b', annotation = 'q.Mark')",
            "@q.Gen record C(@q.Mark int a, @Deprecated ⟦@q.Mark⟧ int b) {}",
        ),
        // The annotation of the record itself, with and without a cause.
        (
            "report('said', annotation = 'q.Gen')",
            "⟦@q.Gen⟧ record C(@q.Mark int a) {}",
        ),
        ("report('said')", "⟦@q.Gen⟧ record C(@q.Mark int a) {}"),
        // A static field of the record is a field like any other.
        (
            "report('said', cause = 's', annotation = 'q.Mark')",
            "@q.Gen record C(@q.Mark int a) { ⟦@q.Mark⟧ static int s; }",
        ),
    ] {
        expect(facts, marked, error);
    }
    expect(
        "report('said', cause = 'a', annotation = 'q.Mark', error = False)",
        "@q.Gen record C(⟦@q.Mark⟧ int a) {}",
        "ExtensionWarning(plug, said)",
    );
}

/// REQ-1487, REQ-1488: a report about a member a plugin was given is at that
/// member, and the field of a record component stands for the component.
#[test]
fn a_report_about_a_member_is_at_that_member() {
    let error = "ExtensionError(plug, said)";
    for (facts, marked) in [
        (
            "report('said', slot = cls.fields[1].slot)",
            "@q.Gen class C { int f, ⟦g⟧; }",
        ),
        (
            "report('said', slot = cls.fields[1].slot, annotation = 'q.Mark')",
            "@q.Gen class C { @q.Mark int f; ⟦@q.Mark⟧ int g; }",
        ),
        (
            "report('said', slot = cls.methods[0].slot, annotation = 'q.Mark')",
            "@q.Gen class C { @q.Mark int f; @Deprecated ⟦@q.Mark⟧ void m() {} }",
        ),
        (
            "report('said', slot = cls.methods[1].slot)",
            "@q.Gen class C { void m() {} void ⟦n⟧() {} }",
        ),
        (
            "report('said', slot = cls.fields[1].slot)",
            "@q.Gen record C(int a, int ⟦b⟧) {}",
        ),
        (
            "report('said', slot = cls.fields[1].slot, annotation = 'q.Mark')",
            "@q.Gen record C(@q.Mark int a, @Deprecated ⟦@q.Mark⟧ int b) {}",
        ),
    ] {
        expect(facts, marked, error);
    }
}

/// An annotation index counts the annotations of one declaration, so a
/// component without the annotation a report names makes the plugin fail,
/// also where its record or another component has it.
#[test]
fn a_report_at_an_annotation_its_declaration_lacks_fails_the_plugin() {
    for (facts, text) in [
        (
            "report('said', cause = 'a', annotation = 'q.Gen')",
            "@q.Gen record C(int a) {}",
        ),
        (
            "report('said', cause = 'a', annotation = 'q.Mark')",
            "@q.Gen record C(int a, @q.Mark int b) {}",
        ),
        (
            "report('said', slot = cls.fields[0].slot, annotation = 'q.Mark')",
            "@q.Gen record C(int a, @q.Mark int b) {}",
        ),
        (
            "report('said', annotation = 'q.Mark')",
            "@q.Gen record C(@q.Mark int a) {}",
        ),
        (
            "report('said', cause = 'f', annotation = 'q.Gen')",
            "@q.Gen class C { int f; }",
        ),
    ] {
        let project = project(text, &[plugin("plug", &format!("return [{facts}]"))]);
        let kinds: Vec<_> = check(&project).iter().map(|d| d.kind).collect();
        assert_eq!(
            kinds,
            [DiagnosticKind::ExtensionFailed],
            "{facts} on {text}"
        );
    }
}

/// Each class is reported on its own, a record within a class or another
/// record at its own components.
#[test]
fn a_report_about_a_component_of_a_nested_record_is_in_that_record() {
    for marked in [
        "class C { @q.Gen record D(@q.Mark int a, ⟦@q.Mark⟧ int b) {} }",
        "record C(@q.Mark int b) { @q.Gen record D(int a, ⟦@q.Mark⟧ int b) {} }",
        "@q.Gen record C(⟦@q.Mark⟧ int b) { @q.Gen record D(int a, ⟦@q.Mark⟧ int b) {} }",
    ] {
        let facts = "report('said', cause = 'b', annotation = 'q.Mark')";
        expect(facts, marked, "ExtensionError(plug, said)");
    }
}

/// A report follows an edit of the header it is in, and one of a body leaves
/// it where it was.
#[test]
fn a_report_follows_an_edit_of_its_record() {
    let body = "return [report('said', cause = 'b', annotation = 'q.Mark')]";
    let first = "@q.Gen record C(@q.Mark int a, @q.Mark int b) { int m() { return 1; } }";
    let mut project = project(first, &[plugin("plug", body)]);
    let at = |project: &Project| -> Vec<usize> {
        check(project)
            .iter()
            .map(|d| d.range.end().into())
            .collect()
    };
    let mark = "@q.Mark";
    let second_mark = first.rfind(mark).unwrap() + mark.len();
    assert_eq!(at(&project), [second_mark]);
    project.edit(FILE, &first.replace("return 1", "return 23"));
    assert_eq!(at(&project), [second_mark]);
    let swapped = "@q.Gen record C(@q.Mark int b, @q.Mark int a) { int m() { return 1; } }";
    project.edit(FILE, swapped);
    assert_eq!(at(&project), [swapped.find(mark).unwrap() + mark.len()]);
}

/// REQ-1487, REQ-1488: the plugin says whether its report is an error, and
/// each kind has a level of its own. `off` keeps a failed plugin and a
/// warning from being reported and not an error, which fails the build.
#[test]
fn errors_and_warnings_are_reported_at_their_own_levels() {
    use DiagnosticKind::{ExtensionError, ExtensionFailed, ExtensionWarning};

    let marked = "@q.Gen class C { void m() { var a = 1; } }";
    let build = || {
        let mut plug = extension_info("plug", "q.Gen");
        plug.referenced_names.push("q.Nope".into());
        let host = MockExtensionHost::new(vec![plug, extension_info("broken", "q.Gen")]);
        host.script(
            "plug",
            "C",
            Ok(PluginOutput {
                facts: vec![
                    report("e", true),
                    report("w", false),
                    Fact::ReportUses {
                        name: "q.Nope".into(),
                        message: "u".to_owned(),
                        error: true,
                    },
                    Fact::ReportUses {
                        name: "q.Nope".into(),
                        message: "u".to_owned(),
                        error: false,
                    },
                ],
                ..PluginOutput::default()
            }),
        );
        host.script(
            "broken",
            "C",
            Err(PluginFailure::Error("boom".to_owned()).into()),
        );
        let mut project = Project::new(&[(FILE, marked)]);
        project
            .db
            .db_mut()
            .set_extension_host(Arc::new(host), BTreeSet::new(), BTreeSet::new());
        project
    };
    let kinds = |project: &Project| -> Vec<_> { check(project).iter().map(|d| d.kind).collect() };
    assert_eq!(
        kinds(&build()),
        [ExtensionFailed, ExtensionError, ExtensionWarning]
    );
    for (off, left) in [
        (ExtensionFailed, vec![ExtensionError, ExtensionWarning]),
        (ExtensionWarning, vec![ExtensionFailed, ExtensionError]),
        (
            ExtensionError,
            vec![ExtensionFailed, ExtensionError, ExtensionWarning],
        ),
    ] {
        let project = build().levels(&[("**", off, None)]);
        assert_eq!(kinds(&project), left, "{off:?} off");
    }
    let project = build().levels(&[("**", ExtensionWarning, Some(Severity::Hint))]);
    assert_eq!(kinds(&project).len(), 3);
}

/// REQ-1490: a local variable or an enhanced `for` variable whose written
/// type is the name is reported at its own name.
#[test]
fn a_local_variable_whose_type_is_the_name_is_reported_at_its_name() {
    let uses = "report_uses('lombok.val', 'said')";
    let body = |statements: &str| {
        format!(
            "import lombok.val;\n\
             @q.Gen class C {{ val field; void m(val p) {{ {statements} }} }}"
        )
    };
    for statements in [
        "val ⟦a⟧ = 1;",
        "final val ⟦a⟧ = 1;",
        "lombok.val ⟦a⟧ = 1;",
        "for (val ⟦a⟧ : list) {}",
        "for (final val ⟦a⟧ : list) { val ⟦b⟧ = a; }",
        "for (val ⟦i⟧ = 0;;) {}",
        "Runnable r = () -> { val ⟦a⟧ = 1; };",
        "int a = 1;",
        "other.val a = 1;",
        "val<String> a = null;",
        "val.Inner a = null;",
        "a = val;",
    ] {
        expect(uses, &body(statements), "ExtensionError(plug, said)");
    }
    expect(
        "report_uses('lombok.val', 'said', error = False)",
        &body("val ⟦a⟧ = 1;"),
        "ExtensionWarning(plug, said)",
    );
    // The simple name means nothing without the import.
    expect(
        uses,
        "@q.Gen class C { void m() { val a = 1; } }",
        "ExtensionError(plug, said)",
    );
}

/// REQ-1490: an annotation that is the name is reported where it is, on a
/// parameter, a local variable or a local class.
#[test]
fn an_annotation_in_a_body_or_on_a_parameter_is_reported_where_it_is() {
    let uses = "report_uses('q.Mark', 'said')";
    for marked in [
        "@q.Gen class C { void m(⟦@q.Mark⟧ int p, int q) {} }",
        "@q.Gen class C { C(⟦@q.Mark(1)⟧ int p) {} }",
        "@q.Gen class C { void m() { ⟦@q.Mark⟧ int a = 1; } }",
        "@q.Gen class C { void m() { ⟦@q.Mark⟧ final class L {} } }",
        "@q.Gen class C { void m() { for (⟦@q.Mark⟧ int a : b) {} } }",
        // A member, a member class and the class itself are no uses.
        "@q.Gen @q.Mark class C { @q.Mark int f; @q.Mark void m() {} @q.Mark class D {} }",
        "@q.Gen class C { void m(@q.Other int p) {} }",
    ] {
        expect(uses, marked, "ExtensionError(plug, said)");
    }
}

/// A use belongs to the innermost class that asked about any name, so a
/// class nested in one that asked doesn't repeat its report.
#[test]
fn a_use_is_reported_for_the_innermost_class_that_asked() {
    let asks = "return [report_uses('q.Mark', cls.name)]";
    let use_in = "void m(@q.Mark int p) {}";
    let messages = |text: &str, body: &str| -> Vec<String> {
        let project = project(text, &[plugin("plug", body)]);
        check(&project)
            .iter()
            .map(|d| d.args[1].to_string())
            .collect()
    };
    let nested = format!("@q.Gen class C {{ {use_in} @q.Gen class D {{ {use_in} }} }}");
    assert_eq!(messages(&nested, asks), ["C", "D"]);
    // `D` has no request of its own.
    let inside = format!("@q.Gen class C {{ class D {{ {use_in} }} }}");
    assert_eq!(messages(&inside, asks), ["C"]);
    // A class that asked about another name owns what is inside it.
    let other = "return [report_uses('q.Mark' if cls.name == 'C' else 'q.Else', cls.name)]";
    assert_eq!(messages(&nested, other), ["C"]);
    let beside = format!("@q.Gen class C {{}} class D {{ {use_in} }}");
    assert!(messages(&beside, asks).is_empty());
}

/// Each request about a name is answered, in the order of the plugins.
#[test]
fn every_request_about_one_name_is_reported_at_each_use() {
    let text = "@q.Gen class C { void m(@q.Mark int p) {} }";
    let plugins = [
        plugin(
            "one",
            "return [report_uses('q.Mark', 'a'), report_uses('q.Mark', 'b', error = False)]",
        ),
        plugin("two", "return [report_uses('q.Mark', 'c')]"),
    ];
    let found: Vec<String> = check(&project(text, &plugins))
        .iter()
        .map(described)
        .collect();
    assert_eq!(
        found,
        [
            "ExtensionError(one, a)",
            "ExtensionWarning(one, b)",
            "ExtensionError(two, c)"
        ]
    );
}

/// A file no plugin says anything about has no finding, and neither has a
/// Kotlin file, whose classes no annotation processor of javac sees.
#[test]
fn a_file_without_reports_has_no_finding() {
    expect("", "@q.Gen class C { void m() { val a = 1; } }", "");
    expect("report('said')", "class C {}", "");
    let mut kotlin = Project::new(&[("app/main/C.kt", "@q.Gen class C")]);
    let mut host = StarlarkHost::default();
    host.load_source(&plugin("plug", "return [report('said')]"))
        .unwrap();
    let db = kotlin.db.db_mut();
    db.set_extension_host(Arc::new(host), BTreeSet::new(), BTreeSet::new());
    let file = kotlin.file("app/main/C.kt");
    let checks = [Box::new(ExtensionFailedCheck) as _];
    assert!(run_semantic_checks(kotlin.db.db(), file, &checks).is_empty());
}
