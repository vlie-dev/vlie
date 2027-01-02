// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::sync::Arc;

use vlie_extension_starlark::{ExtensionOrigin, ExtensionSource, StarlarkHost};
use vlie_salsa::TestDb;

use vlie_analysis::semantic::semantic_diagnostics;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};

fn manifest(id: &str) -> String {
    format!(
        "[extension]\nid = \"{id}\"\nversion = \"0.1.0\"\napi = \">=1.0, <2.0\"\nkinds = [\"plugin\"]\n\n[plugin]\nentry = \"{id}.star\"\n\n[enable]\nalways = true\n"
    )
}

fn source(id: &str, annotation: &str, body: &str) -> ExtensionSource {
    ExtensionSource {
        origin: ExtensionOrigin::Bundled,
        manifest: Arc::from(manifest(id)),
        entry: Arc::from(format!(
            "def _members(cls):\n{body}\n\nPLUGIN = plugin(annotations = [\"{annotation}\"], members = _members)\n"
        )),
    }
}

/// REQ-8814: a plugin that fails on a class reports J33058 at that
/// class's name, and neither the file's other classes, another file, nor
/// another extension lose their results.
#[test]
fn a_failing_extension_reports_at_its_class_and_nothing_else_changes() {
    let mut db = TestDb::new();
    let text = "@q.Gen class C {}\n@q.Ok class D {}\n";
    let (first, _) = db.add_java(text);
    let (second, _) = db.add_java("@q.Ok class E {}\n");
    let sources: Arc<[ExtensionSource]> = Arc::from(vec![
        source("broken", "q.Gen", "    fail(\"boom\")"),
        source(
            "good",
            "q.Ok",
            "    return [report(\"fine\", error = False)]",
        ),
    ]);
    let mut host = StarlarkHost::default();
    for source in sources.iter() {
        host.load_source(source).unwrap();
    }
    db.db_mut()
        .set_extension_host(Arc::new(host), BTreeSet::new(), BTreeSet::new());
    db.seal_workspace();

    let of = |file, kind: DiagnosticKind| -> Vec<Diagnostic> {
        semantic_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == kind)
            .cloned()
            .collect()
    };
    let failed = of(first, DiagnosticKind::ExtensionFailed);
    let [failure] = &failed[..] else {
        panic!("one J33058 in the first file: {failed:?}");
    };
    let at = usize::from(failure.range.start())..usize::from(failure.range.end());
    assert_eq!(text[at].trim(), "C", "reported at the failing class's name");
    assert_eq!(of(first, DiagnosticKind::ExtensionWarning).len(), 1);
    assert!(of(second, DiagnosticKind::ExtensionFailed).is_empty());
    assert_eq!(of(second, DiagnosticKind::ExtensionWarning).len(), 1);
}

/// REQ-1398, REQ-1448: a plugin that passes a budget reports J33058 with
/// the limit it passed.
#[test]
fn a_budget_overrun_reports_the_limit_it_passed() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("@q.Loops class C {}\n@q.Grows class D {}\n");
    let sources: Arc<[ExtensionSource]> = Arc::from(vec![
        source(
            "loops",
            "q.Loops",
            "    return [0 for i in range(2147483647) if False]",
        ),
        source("grows", "q.Grows", "    return [0] * 4000000"),
    ]);
    let mut host = StarlarkHost::default();
    for source in sources.iter() {
        host.load_source(source).unwrap();
    }
    db.db_mut()
        .set_extension_host(Arc::new(host), BTreeSet::new(), BTreeSet::new());
    db.seal_workspace();

    let messages: Vec<String> = semantic_diagnostics(db.db(), file)
        .iter()
        .filter(|d| d.kind == DiagnosticKind::ExtensionFailed)
        .map(|d| d.message().to_string())
        .collect();
    let expected = |id: &str, class: &str, why: &str| {
        format!(
            "The extension '{id}' failed on class '{class}', so Vlie shows none of the members it adds there: {why}"
        )
    };
    assert_eq!(
        messages,
        [
            expected("loops", "C", "it ran more than 82430 ticks"),
            expected("grows", "D", "its heap grew past 10485760 bytes"),
        ]
    );
}

#[test]
fn unsupported_kotlin_outputs_report_extension_failure() {
    for (output, expected) in [
        ("add_supertype(class_type(\"Parent\"))", "add_supertype"),
        ("synthesize_companion()", "synthesize_companion"),
        ("synthesize_object(\"Singleton\")", "synthesize_object"),
        (
            "synthesize_top_level(property(\"top\", class_type(\"String\")))",
            "synthesize_top_level",
        ),
        ("modify(modality = \"open\")", "modify"),
        ("property(\"value\", class_type(\"String\"))", "property"),
        (
            "method(\"callback\", function_type([], class_type(\"String\")))",
            "function_type",
        ),
        (
            "method(\"hidden\", primitive_type(\"void\"), access = \"internal\")",
            "method",
        ),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_java("@q.Gen class C {}");
        let body =
            format!("    return [method(\"generated\", primitive_type(\"void\")), {output}]");
        let sources = [source("kotlin", "q.Gen", &body)];
        let mut host = StarlarkHost::default();
        for source in &sources {
            host.load_source(source).unwrap();
        }
        db.db_mut()
            .set_extension_host(Arc::new(host), BTreeSet::new(), BTreeSet::new());
        db.seal_workspace();
        let diagnostics = semantic_diagnostics(db.db(), file);
        let failure = diagnostics
            .iter()
            .find(|d| d.kind == DiagnosticKind::ExtensionFailed)
            .unwrap();
        assert!(failure.args[2].contains(expected));
        assert!(
            vlie_extension_declarations::extensions::java_declarations(db.db(), file)
                .synthetic_members()
                .is_empty()
        );
    }
}

/// REQ-1487: a report a record component caused is shown at the component's
/// name, or at the annotation of the component it names, and never at an
/// annotation of the record in the same place of its list.
#[test]
fn a_report_at_a_record_component_is_shown_at_the_component() {
    let text = "@q.Gen @q.Two record R(int x, @q.A @q.B String y) {}";
    for (arguments, shown) in [
        ("cause = \"x\"", "x"),
        ("cause = \"y\"", "y"),
        ("cause = \"y\", annotation = \"q.A\"", "@q.A"),
        ("cause = \"y\", annotation = \"q.B\"", "@q.B"),
        ("annotation = \"q.Two\"", "@q.Two"),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        let body = format!("    return [report(\"here\", error = False, {arguments})]");
        let mut host = StarlarkHost::default();
        host.load_source(&source("gen", "q.Gen", &body)).unwrap();
        db.db_mut()
            .set_extension_host(Arc::new(host), BTreeSet::new(), BTreeSet::new());
        db.seal_workspace();
        let found: Vec<&str> = semantic_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::ExtensionWarning)
            .map(|d| text[usize::from(d.range.start())..usize::from(d.range.end())].trim())
            .collect();
        assert_eq!(found, [shown], "report({arguments})");
    }
}

/// REQ-1509 applies to constructors of wholly generated classes too.
#[test]
fn generated_nested_class_checks_constructor_assignments() {
    for (assigns, expected) in [("[]", 1), ("[\"value\"]", 0)] {
        let mut db = TestDb::new();
        let text = "@q.Gen class C {}";
        let (file, _) = db.add_java(text);
        let body = format!(
            "    return [nested_class(\"N\", [field(\"value\", primitive_type(\"int\"), final = True), constructor(assigns = {assigns}, origin = \"q.Gen\")])]"
        );
        let mut host = StarlarkHost::default();
        host.load_source(&source("generated", "q.Gen", &body))
            .unwrap();
        db.db_mut()
            .set_extension_host(Arc::new(host), BTreeSet::new(), BTreeSet::new());
        db.seal_workspace();
        let diagnostics = vlie_analysis::composition::all_diagnostics(db.db(), file);
        assert!(
            !diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::ExtensionFailed),
            "{diagnostics:?}"
        );
        let unassigned: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::VariableMightNotBeInitialized)
            .collect();
        assert_eq!(unassigned.len(), expected, "{assigns}: {diagnostics:?}");
        for diagnostic in unassigned {
            let at = usize::from(diagnostic.range.start())..usize::from(diagnostic.range.end());
            assert_eq!(&text[at], "@q.Gen");
            assert!(diagnostic.message().contains("value"));
        }
    }
}
