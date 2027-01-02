// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Combined runner for the eight layer gold trees under `tests/layers/`.
//!
//! Each fixture has its own trial and database. Running them in one process
//! shares the JDK and standard library indexes across all trials.
//!
//! Filter or regenerate a single layer dump with:
//! `UPDATE_EXPECT=1 cargo test --workspace --test layers -- cst::`

use vlie_test_support as _;

mod semantic_dump;

use libtest_mimic::Arguments;
use vlie_core::Language;
use vlie_gold::GoldWriter;
use vlie_gold::layer::layer_trials;

fn render_lexer(writer: &GoldWriter) -> String {
    (0..writer.files().len())
        .map(|index| {
            let file = &writer.files()[index];
            vlie_gold::lex_parse::lexer_section(
                &file.content,
                file.language,
                writer.label(index),
                &writer.logical_path(index),
            )
        })
        .collect()
}

fn render_items(writer: &GoldWriter) -> String {
    (0..writer.files().len())
        .map(|index| {
            let tree = vlie_item_tree::queries::item_tree(
                writer.test_db().db(),
                writer.source_file(index),
            );
            match writer.label(index) {
                Some(label) => format!("\n## ItemTree [{label}]\n{tree:#?}\n"),
                None => format!("\n## ItemTree\n{tree:#?}\n"),
            }
        })
        .collect()
}

fn render_hir(writer: &GoldWriter) -> String {
    let primary = writer.primary_file();
    let (_, sections) = vlie_gold::hir::run(writer.test_db(), primary, writer.primary_language());
    sections.concat()
}

fn render_resolve(writer: &GoldWriter) -> String {
    let db = writer.test_db();
    let primary = writer.primary_file();
    let content = &writer.files()[writer.files().len() - 1].content;
    let (_, mut out) = vlie_gold::resolve::run_import_map(db, primary);
    out.push_str(&vlie_gold::resolve::run_resolution(db, primary, content));
    out.push_str(&vlie_gold::resolve::run_visible_names(db, primary, content).concat());
    out.push_str(&vlie_gold::resolve::run_type_aliases(db, primary));
    out
}

fn render_types(writer: &GoldWriter) -> String {
    let primary = writer.primary_file();
    let file_id = primary.file_id(writer.test_db().db());
    let content = &writer.files()[writer.files().len() - 1].content;
    let (_, sections) = vlie_gold::infer::run(
        writer.test_db(),
        primary,
        file_id,
        writer.primary_language(),
        content,
    );
    sections.concat()
}

fn flow_point(point: vlie_hir_queries::flow::FlowPoint<'_>) -> String {
    use vlie_hir_queries::{HirNode, flow::FlowPoint};
    let (node, suffix) = match point {
        FlowPoint::Enter(node) => (node, "in"),
        FlowPoint::Exit(node) => (node, "out"),
        FlowPoint::Class(class) => return format!("Class({class:?})"),
        FlowPoint::Outcome { expr, value } => {
            return format!("e{}.{}", expr.into_raw().into_u32(), value);
        }
        FlowPoint::Pattern(pat) => return format!("p{}.test", pat.into_raw().into_u32()),
        FlowPoint::MatchMiss(expr) => return format!("e{}.miss", expr.into_raw().into_u32()),
        FlowPoint::DefaultArgument(expr) => {
            return format!("e{}.default", expr.into_raw().into_u32());
        }
        FlowPoint::BodyEntry => return "body-entry".into(),
        FlowPoint::BodyExit => return "body-exit".into(),
        FlowPoint::ReturnExit => return "return-exit".into(),
        FlowPoint::InvokeLambda(expr) => return format!("e{}.invoke", expr.into_raw().into_u32()),
        FlowPoint::LambdaReturn(expr) => return format!("e{}.return", expr.into_raw().into_u32()),
        FlowPoint::LambdaAbruptExit(expr) => {
            return format!("e{}.abrupt", expr.into_raw().into_u32());
        }
        FlowPoint::CatchDispatch(expr) => return format!("e{}.catch", expr.into_raw().into_u32()),
        FlowPoint::FinallyEnter { clause, route } => {
            return format!("e{}.finally-enter-{route}", clause.into_raw().into_u32());
        }
        FlowPoint::FinallyResume { clause, route } => {
            return format!("e{}.finally-resume-{route}", clause.into_raw().into_u32());
        }
        FlowPoint::AbruptExit => return "abrupt-exit".into(),
    };
    match node {
        HirNode::Expr(expr) => format!("e{}.{suffix}", expr.into_raw().into_u32()),
        HirNode::Stmt(stmt) => format!("s{}.{suffix}", stmt.into_raw().into_u32()),
    }
}

fn render_flow_stages<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    label: &str,
) -> String {
    use std::fmt::Write;
    let skeleton = vlie_hir_queries::flow::flow_skeleton(db, func);
    let infer = vlie_inference_bodies::inference(db, func);
    let mut points: Vec<_> = skeleton
        .edges()
        .map(|(from, _)| from)
        .chain(infer.dead_normal_exits().iter().map(|&expr| {
            vlie_hir_queries::flow::FlowPoint::Exit(vlie_hir_queries::HirNode::Expr(expr))
        }))
        .map(|from| (flow_point(from), from))
        .collect();
    points.sort_by(|left, right| left.0.cmp(&right.0));
    points.dedup_by(|left, right| left.1 == right.1);
    let mut output = format!("\n## Skeleton ({label})\n");
    for (name, point) in &points {
        for edge in skeleton.successors(*point) {
            let _ = writeln!(
                output,
                "{name} --{:?}--> {}",
                edge.kind,
                flow_point(edge.target)
            );
        }
    }
    let _ = writeln!(output, "\n## Typed flow ({label})");
    for (name, point) in points {
        for edge in infer.typed_successors(&skeleton, point) {
            let _ = writeln!(
                output,
                "{name} --{:?}--> {}",
                edge.kind,
                flow_point(edge.target)
            );
        }
    }
    output
}

fn render_flow(writer: &GoldWriter) -> String {
    let db = writer.test_db();
    let primary = writer.primary_file();
    let functions = match writer.primary_language() {
        Language::Java => vlie_gold::hir::collect_java_functions(db, primary),
        _ => vlie_gold::hir::collect_kotlin_functions(db, primary),
    };
    functions
        .iter()
        .map(|(label, function)| {
            // Print the same diagnostic graph for each language, including
            // the cached structural plan and the scopes in force. A
            // declaration without a body has only its entry and exit.
            let graph = match vlie_cfg_queries::body_flow_graph(db.db(), *function) {
                Some(graph) => graph,
                None => {
                    let body = vlie_hir_queries::function_body(db.db(), *function);
                    std::sync::Arc::new(vlie_cfg_queries::cfg(
                        &body.body,
                        &body.scopes,
                        &Default::default(),
                        &Default::default(),
                    ))
                }
            };
            format!(
                "{}\n## CFG ({label})\n{}",
                render_flow_stages(db.db(), *function, label),
                graph.display()
            )
        })
        .collect()
}

fn main() {
    let args = Arguments::from_args();
    let mut trials = Vec::new();
    trials.extend(layer_trials("lexer", "lexer", render_lexer));
    trials.extend(layer_trials("cst", "cst", vlie_gold::lex_parse::cst_layer));
    trials.extend(layer_trials("items", "items", render_items));
    trials.extend(layer_trials("items", "hir", render_hir));
    trials.extend(layer_trials("resolve", "resolve", render_resolve));
    trials.extend(layer_trials("types", "types", render_types));
    trials.extend(layer_trials("flow", "flow", render_flow));
    trials.extend(layer_trials("semantic", "semantic", semantic_dump::render));
    libtest_mimic::run(&args, trials).exit();
}
