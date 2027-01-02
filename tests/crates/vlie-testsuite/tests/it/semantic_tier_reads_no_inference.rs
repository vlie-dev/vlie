// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic tier never reads an expression's inferred type (REQ-2912).
//!
//! A semantic check reads the CST and declarations. A rule that needs an
//! inferred type or a body's call and name resolutions belongs to the HIR
//! tier (`vlie-analysis-hir-java` or `vlie-analysis-hir-kotlin`), so a body's inference result
//! doesn't reach `semantic_diagnostics`. This test reads the sources of the
//! semantic tier and fails on a line that names `inference`, `infer_body`,
//! `expr_type` or `implicit_receivers_at`, the entry points to an inference
//! result, as a call, an import (aliased or on a line of its own), or a
//! function value.

use std::path::PathBuf;

use vlie_gold::layer::workspace_root;

use crate::sources;

/// The entry points to an inference result.
const ENTRY_POINTS: [&str; 4] = [
    "inference",
    "infer_body",
    "expr_type",
    "implicit_receivers_at",
];

/// Whether a line of Rust source, its `//` comment dropped, names one of the
/// [`ENTRY_POINTS`] as an identifier of its own. A method `x.inference()` and
/// a longer identifier such as `inference_cyclic` don't count.
fn reads_inference(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or("");
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    ENTRY_POINTS.iter().any(|name| {
        code.match_indices(name).any(|(at, word)| {
            let before = code[..at].chars().next_back();
            let after = code[at + word.len()..].chars().next();
            before.is_none_or(|c| !is_ident(c) && c != '.') && after.is_none_or(|c| !is_ident(c))
        })
    })
}

#[test]
fn the_matcher_reads_every_call_path_and_import() {
    for line in [
        "let r = vlie_inference_bodies::inference(db, func);",
        "let r = vlie_inference_bodies::inference (db, func);",
        "let r = inference(db, func);",
        "let r = vlie_inference_bodies::infer_body(db, func);",
        "use vlie_inference_bodies::inference;",
        "use vlie_inference_bodies::{inference, member_parameters};",
        "pub use vlie_inference_bodies::infer_body;",
        "let r = vlie_inference_bodies::expr_type(db, func, expr);",
        "let r = vlie_inference_bodies::implicit_receivers_at(db, func, scope);",
        "let f = vlie_inference_bodies::inference;",
        "    inference as inferred,",
        "    infer_body,",
    ] {
        assert!(reads_inference(line), "line: {line:?}");
    }
    for line in [
        "let r = vlie_inference_bodies::inference_cyclic(db, func);",
        "let r = result.inference(db);",
        "// calls vlie_inference_bodies::inference(db, func) elsewhere",
        "/// the body under inference (JLS 6.6.1)",
        "let r = type_inference(db);",
        "let r = vlie_inference_bodies::member_parameters(db);",
    ] {
        assert!(!reads_inference(line), "line: {line:?}");
    }
}

fn inference_read_offenders(files: &[PathBuf]) -> Vec<String> {
    files
        .iter()
        .flat_map(|f| {
            let text = sources::read(f);
            text.lines()
                .enumerate()
                .filter(|(_, line)| reads_inference(line))
                .map(|(i, line)| format!("{}:{}: {}", f.display(), i + 1, line.trim()))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn inference_read_scan_rejects_offending_semantic_files() {
    let dir = tempfile::tempdir().unwrap();
    let clean = dir.path().join("clean.rs");
    let dirty = dir.path().join("dirty.rs");
    std::fs::write(&clean, "pub fn check() { let _ = type_inference(db); }\n").unwrap();
    std::fs::write(
        &dirty,
        "pub fn check() {\n    let _ = vlie_inference_bodies::inference(db, func);\n}\n",
    )
    .unwrap();
    let offenders = inference_read_offenders(&[clean, dirty]);
    assert_eq!(offenders.len(), 1, "{offenders:?}");
    assert!(offenders[0].contains("dirty.rs:2:"));
}

#[test]
fn no_semantic_check_reads_an_inference_result() {
    let analysis_root = workspace_root().join("crates/analysis");
    let mut files = Vec::new();
    files.push(analysis_root.join("vlie-analysis/src/semantic.rs"));
    files.push(analysis_root.join("vlie-analysis-semantic-context/src/semantic.rs"));
    files.extend(sources::rust_files(
        &analysis_root.join("vlie-analysis-semantic-context/src/semantic"),
        |_| false,
    ));
    for owner in [
        "vlie-analysis-declarations-kotlin/src/semantic",
        "vlie-analysis-inheritance-kotlin/src/semantic",
        "vlie-analysis-declarations-java/src",
        "vlie-analysis-inheritance-java/src",
        "vlie-analysis-types-java/src",
        "vlie-analysis-annotations-java/src",
        "vlie-analysis-documentation-java/src",
    ] {
        files.extend(sources::rust_files(&analysis_root.join(owner), |_| false));
    }
    let offenders = inference_read_offenders(&files);
    assert!(
        offenders.is_empty(),
        "the semantic tier reads inference results; move the rule to the HIR tier:\n{}",
        offenders.join("\n")
    );
}
