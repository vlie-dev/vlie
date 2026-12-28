// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic tier never reads an expression's inferred type (REQ-2912).
//!
//! A semantic check reads the CST and declarations. A rule that needs an
//! inferred type or a body's call and name resolutions belongs to the HIR
//! tier (`crates/vlie-analysis/src/hir`), so a body's inference result
//! doesn't reach `semantic_diagnostics`. This test reads the sources of the
//! semantic tier and fails on a line that names `inference`, `infer_body`,
//! `expr_type` or `implicit_receivers_at`, the entry points to an inference
//! result, as a call, an import (aliased or on a line of its own), or a
//! function value.

use std::fs;
use std::path::{Path, PathBuf};

/// The `.rs` files under `dir`, in no order.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("a readable source directory") {
        let path = entry.expect("a readable entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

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
        "let r = vlie_infer::inference(db, func);",
        "let r = vlie_infer::inference (db, func);",
        "let r = inference(db, func);",
        "let r = vlie_infer::infer_body(db, func);",
        "use vlie_infer::inference;",
        "use vlie_infer::{inference, member_parameters};",
        "pub use vlie_infer::infer_body;",
        "let r = vlie_infer::expr_type(db, func, expr);",
        "let r = vlie_infer::implicit_receivers_at(db, func, scope);",
        "let f = vlie_infer::inference;",
        "    inference as inferred,",
        "    infer_body,",
    ] {
        assert!(reads_inference(line), "line: {line:?}");
    }
    for line in [
        "let r = vlie_infer::inference_cyclic(db, func);",
        "let r = result.inference(db);",
        "// calls vlie_infer::inference(db, func) elsewhere",
        "/// the body under inference (JLS 6.6.1)",
        "let r = type_inference(db);",
        "let r = vlie_infer::member_parameters(db);",
    ] {
        assert!(!reads_inference(line), "line: {line:?}");
    }
}

#[test]
fn no_semantic_check_reads_an_inference_result() {
    let analysis = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-analysis/src");
    let mut files = vec![analysis.join("semantic.rs")];
    rust_files(&analysis.join("semantic"), &mut files);
    assert!(
        files.len() > 1 && files.iter().all(|f| f.is_file()),
        "the semantic tier's sources were not found under {}",
        analysis.display()
    );
    let offenders: Vec<String> = files
        .iter()
        .flat_map(|f| {
            let text = fs::read_to_string(f).expect("a UTF-8 source file");
            text.lines()
                .enumerate()
                .filter(|(_, line)| reads_inference(line))
                .map(|(i, line)| format!("{}:{}: {}", f.display(), i + 1, line.trim()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "the semantic tier reads inference results; move the rule to the HIR tier:\n{}",
        offenders.join("\n")
    );
}
