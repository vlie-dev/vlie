// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Combined runner for the eight layer gold trees under `tests/layers/`
//! and the reachability agreement check over `tests/diagnostics/java/`.
//!
//! Each fixture has its own trial and database. Running them in one process
//! shares the JDK and standard library indexes across all trials.
//!
//! Filter or regenerate a single layer dump with:
//! `UPDATE_EXPECT=1 cargo test --workspace --test layers -- cst::`

mod reachability_agreement;

use libtest_mimic::Arguments;
use vlie_common::Language;
use vlie_gold::GoldWriter;
use vlie_gold::layer::{layer_trials, retain_listed};

fn render_lexer(writer: &GoldWriter) -> String {
    (0..writer.files().len())
        .map(|index| {
            let file = &writer.files()[index];
            vlie_gold::lex_parse::lexer_section(&file.content, file.language, writer.label(index))
        })
        .collect()
}

fn render_cst(writer: &GoldWriter) -> String {
    (0..writer.files().len())
        .map(|index| {
            let file = &writer.files()[index];
            vlie_gold::lex_parse::cst_section(
                &writer.logical_path(index),
                &file.content,
                file.language,
                writer.label(index),
            )
        })
        .collect()
}

fn render_items(writer: &GoldWriter) -> String {
    (0..writer.files().len())
        .map(|index| {
            let tree =
                vlie_def::queries::item_tree(writer.test_db().db(), writer.source_file(index));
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
            let graph = match writer.primary_language() {
                Language::Java => {
                    let body = vlie_hir::function_body(db.db(), *function);
                    let infer = vlie_infer::inference(db.db(), *function);
                    let view = vlie_def::ClassViewKey::of_file(db.db(), function.file(db.db()));
                    let exhaustive =
                        vlie_cfg::expected_exhaustive_switches(db.db(), view, &body.body, &infer);
                    let is_enhanced = |switch| exhaustive.contains(&switch);
                    let facts = vlie_resolve::SwitchFacts::new(*function, &is_enhanced);
                    let constants = vlie_resolve::constant::body_constants_with(
                        db.db(),
                        *function,
                        &body,
                        &facts,
                    );
                    vlie_cfg::cfg(&body.body, &body.scopes, &constants, &exhaustive)
                }
                // The Kotlin builder the flow diagnostics run, with its dead
                // edges; a declaration with no body has the `entry -> exit`
                // graph.
                _ => match vlie_cfg::FlowBody::prepare(db.db(), *function) {
                    Some(flow) => flow.graph(),
                    None => {
                        let body = vlie_hir::function_body(db.db(), *function);
                        vlie_cfg::cfg(
                            &body.body,
                            &body.scopes,
                            &Default::default(),
                            &Default::default(),
                        )
                    }
                },
            };
            format!("\n## CFG ({label})\n{}", graph.display())
        })
        .collect()
}

fn render_semantic(writer: &GoldWriter) -> String {
    let diags = vlie_analysis::semantic_diagnostics(writer.test_db().db(), writer.primary_file());
    writer.format_diagnostics("Semantic", &diags)
}

fn main() {
    let args = Arguments::from_args();
    let mut trials = Vec::new();
    trials.extend(layer_trials("lexer", "lexer", render_lexer));
    trials.extend(layer_trials("cst", "cst", render_cst));
    trials.extend(layer_trials("items", "items", render_items));
    trials.extend(layer_trials("items", "hir", render_hir));
    trials.extend(layer_trials("resolve", "resolve", render_resolve));
    trials.extend(layer_trials("types", "types", render_types));
    trials.extend(layer_trials("flow", "flow", render_flow));
    trials.extend(layer_trials("semantic", "semantic", render_semantic));
    let mut agreement = reachability_agreement::trials();
    retain_listed(&mut agreement);
    trials.extend(agreement);
    libtest_mimic::run(&args, trials).exit();
}
