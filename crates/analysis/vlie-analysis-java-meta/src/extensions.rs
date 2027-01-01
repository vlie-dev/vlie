// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the processor plugins say about a Java file's classes (ADR-0686,
//! ADR-0687).
//!
//! `vlie_def::extensions::java_declarations` runs each enabled plugin on
//! each candidate class and records a plugin that raised an error, passed
//! its budget or returned an invalid member or fact, which then gave the
//! class nothing (J33058, REQ-1448), and each error or warning a plugin
//! reported as its processor would (J33059, J33060, REQ-1487, REQ-1488).
//! This check reports each record at the name of the declaration it names.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;
use vlie_def::DeclarationNodeTable;
use vlie_def::extensions::ClassFact;
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J33058, J33059 and J33060 for the file's classes.
pub struct ExtensionFailedCheck;

impl SemanticCheck for ExtensionFailedCheck {
    fn name(&self) -> &'static str {
        "ExtensionFailedCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ExtensionFailed,
            DiagnosticKind::ExtensionError,
            DiagnosticKind::ExtensionWarning,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ExtensionFailedVisitor)
    }
}

struct ExtensionFailedVisitor;

/// The range of the name of the declaration `node`: its own `NAME` child,
/// or for a field the first name below it, or the node itself.
fn name_range(node: &SyntaxNode) -> rowan::TextRange {
    node.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .or_else(|| node.descendants().find(|c| c.kind() == SyntaxKind::NAME))
        .map_or_else(|| node.text_range(), |name| name.text_range())
}

impl SemanticVisitor for ExtensionFailedVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SOURCE_FILE]
    }

    fn visit(&mut self, root: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let enabled = |kind: DiagnosticKind| {
            let on = cx.check_enabled(kind);
            // The semantic driver already counts fixed codes per visit.
            if on && kind.configurable() {
                vlie_runtime::counters::record_check(kind);
            }
            on
        };
        let failed = enabled(DiagnosticKind::ExtensionFailed);
        let errors = enabled(DiagnosticKind::ExtensionError);
        let warnings = enabled(DiagnosticKind::ExtensionWarning);
        let db = cx.db();
        let decls = vlie_def::extensions::java_declarations(db, cx.file());
        let uses: Vec<Use<'_>> = decls
            .facts()
            .iter()
            .filter_map(|f| match &f.fact {
                ClassFact::ReportUses {
                    name,
                    message,
                    error,
                } if if *error { errors } else { warnings } => Some(Use {
                    class: f.class_id,
                    extension: &f.extension,
                    name,
                    message,
                    error: *error,
                }),
                _ => None,
            })
            .collect();
        let failures = if failed { decls.failures() } else { &[] };
        let mut reports = decls
            .reports()
            .iter()
            .filter(|report| if report.error { errors } else { warnings })
            .peekable();
        if failures.is_empty() && reports.peek().is_none() && uses.is_empty() {
            return;
        }
        let declarations = DeclarationNodeTable::new(root, Language::Java);
        for failure in failures {
            let Some(node) = declarations.get(failure.class) else {
                continue;
            };
            out.push(Diagnostic::with_args(
                DiagnosticKind::ExtensionFailed,
                name_range(node),
                [
                    failure.extension.clone(),
                    failure.class_name.clone(),
                    SmolStr::new(&failure.message),
                ],
            ));
        }
        for report in reports {
            let Some(node) = declarations.get(report.at) else {
                continue;
            };
            let kind = if report.error {
                DiagnosticKind::ExtensionError
            } else {
                DiagnosticKind::ExtensionWarning
            };
            // A processor reports at the annotation that asked for the
            // feature when the plugin names one, else on a field at its name
            // and on another declaration where its modifiers start, as
            // javac's `proc.messager` positions show.
            let annotation = report
                .annotation
                .and_then(|index| annotations_of(node).nth(index as usize));
            let range = match annotation {
                Some(a) => a.text_range(),
                None if node.kind() == SyntaxKind::FIELD_DECL => name_range(node),
                None => node
                    .children()
                    .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                    .map_or_else(|| name_range(node), |m| m.text_range()),
            };
            out.push(Diagnostic::with_args(
                kind,
                range,
                [report.extension.clone(), SmolStr::new(&report.message)],
            ));
        }
        if !uses.is_empty() {
            report_uses(cx, root, &declarations, &uses, out);
        }
    }
}

/// A plugin's request to report each use of a name in one class's bodies
/// (ADR-0688, REQ-1490).
struct Use<'a> {
    class: vlie_def::FileAstId,
    extension: &'a SmolStr,
    name: &'a SmolStr,
    message: &'a str,
    error: bool,
}

/// The annotations of the declaration `node`, in source order.
fn annotations_of(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|m| m.children())
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
}

/// The identifiers a name node writes, `lombok.val` as `["lombok", "val"]`,
/// or `None` when it carries type arguments.
fn written_segments(node: &SyntaxNode) -> Option<Vec<String>> {
    if node
        .descendants()
        .any(|d| d.kind() == SyntaxKind::TYPE_ARG_LIST)
    {
        return None;
    }
    let segments: Vec<String> = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| t.text().to_string())
        .collect();
    (!segments.is_empty()).then_some(segments)
}

/// J33059 and J33060 at each use the plugins asked to report: a local or
/// enhanced `for` variable whose written type means a name, at its name,
/// and an annotation meaning one on a local variable, local class or
/// parameter, at the annotation, each in the innermost class that asked.
fn report_uses(
    cx: &SemanticContext<'_>,
    root: &SyntaxNode,
    declarations: &DeclarationNodeTable,
    uses: &[Use<'_>],
    out: &mut Vec<Diagnostic>,
) {
    let names = vlie_def::extensions::WrittenNames::new(cx.db(), cx.file());
    // Keep requests in plugin order. The first requesting ancestor owns
    // the site, even when only an enclosing class asks about this name.
    let mut classes = FxHashMap::default();
    let mut requests = FxHashMap::default();
    for request in uses {
        if let Some(node) = declarations.get(request.class) {
            classes.insert(node, request.class);
            requests
                .entry((request.class, request.name))
                .or_insert_with(Vec::new)
                .push(request);
        }
    }
    let meaning = |node: &SyntaxNode| {
        let segments = written_segments(node)?;
        let segments: Vec<&str> = segments.iter().map(String::as_str).collect();
        names.meaning(&segments)
    };
    let mut report = |at: &SyntaxNode, range: rowan::TextRange, name: &SmolStr| {
        let Some(&class) = at.ancestors().find_map(|node| classes.get(&node)) else {
            return;
        };
        let Some(sites) = requests.get(&(class, name)) else {
            return;
        };
        for u in sites {
            let kind = if u.error {
                DiagnosticKind::ExtensionError
            } else {
                DiagnosticKind::ExtensionWarning
            };
            out.push(Diagnostic::with_args(
                kind,
                range,
                [u.extension.clone(), SmolStr::new(u.message)],
            ));
        }
    };
    for node in root.descendants() {
        let local_class = node.kind() == SyntaxKind::CLASS_DECL
            && node.parent().is_some_and(|p| {
                p.kind() != SyntaxKind::CLASS_BODY && p.kind() != SyntaxKind::SOURCE_FILE
            });
        let declares = matches!(
            node.kind(),
            SyntaxKind::LOCAL_VAR_DECL | SyntaxKind::FOR_EACH_STMT | SyntaxKind::PARAM
        ) || local_class;
        if !declares {
            continue;
        }
        for annotation in annotations_of(&node) {
            if let Some(name) = meaning(&annotation) {
                report(&annotation, annotation.text_range(), &name);
            }
        }
        if matches!(
            node.kind(),
            SyntaxKind::LOCAL_VAR_DECL | SyntaxKind::FOR_EACH_STMT
        ) && let Some(ty) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
            && let Some(name) = meaning(&ty)
        {
            report(&node, name_range(&node), &name);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use vlie_salsa::TestDb;
    use vlie_ext_starlark::{ExtensionOrigin, ExtensionSource, StarlarkHost};

    use super::*;
    use crate::semantic::semantic_diagnostics;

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
        let host = StarlarkHost::from_sources(&sources).unwrap();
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
        let host = StarlarkHost::from_sources(&sources).unwrap();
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
            let host = StarlarkHost::from_sources(&sources).unwrap();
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
                vlie_def::extensions::java_declarations(db.db(), file)
                    .synthetic_members()
                    .is_empty()
            );
        }
    }
}
