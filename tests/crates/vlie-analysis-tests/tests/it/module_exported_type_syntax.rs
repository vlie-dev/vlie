// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_modules::module_graph::exports_leaks::{
    LeakCheck, type_syntax::flatten_class_type,
};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

/// The qualified class-type walk preserves segments and their dots even
/// on a tree deeper than the parser's nesting budget.
#[test]
fn deep_class_type_qualifiers_use_a_worklist() {
    const DEPTH: usize = 10_000;
    let green = std::thread::Builder::new()
        .stack_size(vlie_runtime::depth::stack_size())
        .spawn(|| {
            let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
            let mut builder = rowan::GreenNodeBuilder::new();
            for _ in 0..DEPTH {
                builder.start_node(raw(SyntaxKind::CLASS_TYPE));
            }
            builder.token(raw(SyntaxKind::IDENT), "a");
            builder.finish_node();
            for _ in 1..DEPTH {
                builder.token(raw(SyntaxKind::DOT), ".");
                builder.token(raw(SyntaxKind::IDENT), "b");
                builder.finish_node();
            }
            builder.finish()
        })
        .unwrap()
        .join()
        .unwrap();
    // Retain the tree outside the small-stack worker, including on unwind.
    let retained = green.clone();
    let observed = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let root = SyntaxNode::new_root(green);
            let mut segments = Vec::new();
            let mut args = Vec::new();
            let mut annotations = Vec::new();
            flatten_class_type(&root, &mut segments, &mut args, &mut annotations);
            assert_eq!(segments.len(), DEPTH);
            assert!(segments[0].0.is_none());
            assert_eq!(segments[0].1.text(), "a");
            assert!(segments[1..].iter().all(|(dot, ident)| {
                dot.as_ref().is_some_and(|dot| dot.text() == ".") && ident.text() == "b"
            }));
            assert!(args.is_empty() && annotations.is_empty());
            drop(segments);
            drop(root);
        })
        .unwrap()
        .join();
    // Rowan's green-tree destruction still needs the analysis stack.
    std::thread::Builder::new()
        .stack_size(vlie_runtime::depth::stack_size())
        .spawn(move || drop(retained))
        .unwrap()
        .join()
        .unwrap();
    observed.unwrap();
}

/// A recovered signature deeper than the parser's nesting budget
/// keeps its actual names, including the innermost wildcard array
/// element, and checks arguments before the enclosing name.
#[test]
fn deep_nested_type_arguments_preserve_emission_order() {
    use vlie_core::Language;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_test_mocks::TestDb;

    use vlie_analysis_modules::module_graph::module_graph;

    const DEPTH: usize = 10_000;
    let green = std::thread::Builder::new()
        .stack_size(vlie_runtime::depth::stack_size())
        .spawn(|| {
            let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
            let mut builder = rowan::GreenNodeBuilder::new();
            for level in 0..DEPTH {
                builder.start_node(raw(SyntaxKind::CLASS_TYPE));
                // Intermediate nodes have missing identifiers, so
                // resolving names cannot dominate the deep walk.
                if level == 0 {
                    builder.token(raw(SyntaxKind::IDENT), "I");
                }
                builder.start_node(raw(SyntaxKind::TYPE_ARG_LIST));
                builder.token(raw(SyntaxKind::LT), "<");
                builder.start_node(raw(SyntaxKind::TYPE_ARG));
            }
            builder.start_node(raw(SyntaxKind::WILDCARD_TYPE));
            builder.start_node(raw(SyntaxKind::ARRAY_TYPE));
            builder.start_node(raw(SyntaxKind::CLASS_TYPE));
            builder.token(raw(SyntaxKind::IDENT), "J");
            builder.finish_node();
            builder.finish_node();
            builder.finish_node();
            for _ in 0..DEPTH {
                builder.finish_node();
                builder.token(raw(SyntaxKind::GT), ">");
                builder.finish_node();
                builder.finish_node();
            }
            builder.finish()
        })
        .unwrap()
        .join()
        .unwrap();

    // Keep a green-tree reference outside the small-stack worker
    // so its destruction is stack-safe even if the worker panics.
    let retained = green.clone();
    let observed = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let mut db = TestDb::new();
            db.add_file_at(
                "m/module-info.java",
                "module m { exports api; }",
                Language::Java,
            );
            db.add_file_at(
                "m/internal/I.java",
                "package internal; public class I {}",
                Language::Java,
            );
            db.add_file_at(
                "m/internal/J.java",
                "package internal; public class J {}",
                Language::Java,
            );
            let (file, _) = db.add_file_at(
                "m/api/A.java",
                "package api; import internal.I; import internal.J; public class A {}",
                Language::Java,
            );
            db.seal_workspace();
            let db = db.db();
            let graph = module_graph(db);
            let kind = DiagnosticKind::ExportedApiTypeNotExported;
            let mut out = Vec::new();
            let mut check =
                LeakCheck::new(db, file, &graph, vec![kind], &mut out).expect("module owner");

            let root = SyntaxNode::new_root(green);
            check.ty(&root, false);
            drop(root);
            out
        })
        .unwrap()
        .join();
    std::thread::Builder::new()
        .stack_size(vlie_runtime::depth::stack_size())
        .spawn(move || drop(retained))
        .unwrap()
        .join()
        .unwrap();
    let out = observed.unwrap();
    let kind = DiagnosticKind::ExportedApiTypeNotExported;
    assert_eq!(
        out.iter()
            .map(|d| (d.kind, d.args[1].as_str()))
            .collect::<Vec<_>>(),
        vec![(kind, "internal.J"), (kind, "internal.I")],
    );
}
