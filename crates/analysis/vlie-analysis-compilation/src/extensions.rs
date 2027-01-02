// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the processor plugins say about a Java file's classes (ADR-0686,
//! ADR-0687).
//!
//! `vlie_extension_declarations::extensions::java_declarations` runs each enabled plugin on
//! each candidate class and records a plugin that raised an error, passed
//! its budget or returned an invalid member or fact, which then gave the
//! class nothing (J33058, REQ-1448), and each error or warning a plugin
//! reported as its processor would (J33059, J33060, REQ-1487, REQ-1488).
//! This check reports each record at the name of the declaration it names.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_extension_declarations::extensions::ClassFact;
use vlie_item_tree::decl_syntax::{annotation_nodes, parameter_nodes};
use vlie_item_tree::{DeclarationNodeTable, FileAstId};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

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

/// The range of the name of the field `id`, one of those the declaration
/// `node` declares: `int a, b;` takes an ID for each variable, in order.
fn field_name_range(
    node: &SyntaxNode,
    id: FileAstId,
    declarations: &DeclarationNodeTable,
) -> rowan::TextRange {
    let before = (0..id.0)
        .rev()
        .take_while(|&earlier| declarations.get(FileAstId(earlier)) == Some(node))
        .count();
    node.children()
        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
        .nth(before)
        .map_or_else(|| name_range(node), |declarator| name_range(&declarator))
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
        let decls = vlie_extension_declarations::extensions::java_declarations(db, cx.file());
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
            let Some(declaration) = declarations.get(report.at) else {
                continue;
            };
            let component = report.component.and_then(|index| {
                parameter_nodes(declaration, Language::Java)
                    .into_iter()
                    .nth(index as usize)
            });
            let node = component.as_ref().unwrap_or(declaration);
            let kind = if report.error {
                DiagnosticKind::ExtensionError
            } else {
                DiagnosticKind::ExtensionWarning
            };
            // A processor reports at the annotation that asked for the
            // feature when the plugin names one, else on a field or a record
            // component at its name, as javac places a processor's message.
            // On another declaration the report is at its modifiers, where
            // the annotation that asked stands.
            let annotation = report.annotation.and_then(|index| {
                annotation_nodes(node, Language::Java)
                    .into_iter()
                    .nth(index as usize)
            });
            let range = match annotation {
                Some(a) => a.text_range(),
                None if node.kind() == SyntaxKind::FIELD_DECL => {
                    field_name_range(node, report.at, &declarations)
                }
                None if component.is_some() => name_range(node),
                None => node
                    .children()
                    .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST && !c.text_range().is_empty())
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
    class: FileAstId,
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
    let names = vlie_extension_declarations::extensions::WrittenNames::new(cx.db(), cx.file());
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
