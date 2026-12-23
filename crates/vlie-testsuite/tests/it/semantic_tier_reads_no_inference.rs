// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic tier never reads an expression's inferred type (REQ-2912).
//!
//! A semantic check reads the CST and declarations, so `semantic_diagnostics`
//! doesn't depend on the method bodies of a file and a body edit leaves its
//! result alone. A rule that needs `vlie_infer::inference` or `infer_body`
//! belongs to the HIR tier (`crates/vlie-analysis/src/hir`). This test reads
//! the sources of the semantic tier and fails on a line that calls or imports
//! either function.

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

/// Whether a line of Rust source, its `//` comment dropped, calls the
/// function `name` through any path (`name(`, `vlie_infer::name (`) or
/// imports it with `use`. A method `x.name()` and a longer identifier such
/// as `name_cyclic` don't count.
fn names_function(line: &str, name: &str) -> bool {
    let code = line.split("//").next().unwrap_or("");
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let trimmed = code.trim_start();
    let is_use = trimmed.starts_with("use ") || trimmed.starts_with("pub use ");
    code.match_indices(name).any(|(at, word)| {
        let before = code[..at].chars().next_back();
        let after = &code[at + word.len()..];
        let bounded = before.is_none_or(|c| !is_ident(c) && c != '.')
            && after.chars().next().is_none_or(|c| !is_ident(c));
        bounded && (is_use || after.trim_start().starts_with('('))
    })
}

/// Whether `line` reads an inference result through either entry point.
fn reads_inference(line: &str) -> bool {
    names_function(line, "inference") || names_function(line, "infer_body")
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
