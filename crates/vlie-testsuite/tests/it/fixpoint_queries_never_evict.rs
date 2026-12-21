// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! No fixpoint query is LRU-evicted (REQ-1065, BUG-0854).
//!
//! Salsa cannot tell the memo LRU eviction empties from the one a panicked
//! cycle head leaves, so a query that declares both `lru` and a cycle
//! function or initial value throws `PropagatedPanic` where no query
//! panicked. This test reads every `#[salsa::tracked(...)]` attribute in the
//! workspace's sources and fails on one that declares both.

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

#[test]
fn a_fixpoint_query_declares_no_lru() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in fs::read_dir(&crates).expect("the crates directory") {
        let src = entry.expect("a readable entry").path().join("src");
        if src.is_dir() {
            rust_files(&src, &mut files);
        }
    }
    let mut offenders = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).expect("a UTF-8 source file");
        for (at, _) in text.match_indices("#[salsa::tracked(") {
            let attribute = &text[at..];
            let end = attribute.find(")]\n").map_or(attribute.len(), |e| e + 2);
            let attribute = &attribute[..end];
            let fixpoint = attribute.contains("cycle_fn") || attribute.contains("cycle_initial");
            if fixpoint && attribute.contains("lru") {
                offenders.push(format!(
                    "{}: {}",
                    file.display(),
                    attribute.replace('\n', " ")
                ));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "fixpoint queries that declare lru:\n{}",
        offenders.join("\n")
    );
}

/// Whether a line of Rust source, its `//` comment dropped, names the
/// identifier `inference` as a call, through any path (`inference(`,
/// `crate::inference (`, `super::inference(`), or imports it with `use`.
/// A method `x.inference()` and a longer identifier such as
/// `inference_cyclic` don't count.
fn names_the_dispatcher(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or("");
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let is_use = code.trim_start().starts_with("use ") || code.trim_start().starts_with("pub use ");
    code.match_indices("inference").any(|(at, word)| {
        let before = code[..at].chars().next_back();
        let after = &code[at + word.len()..];
        let bounded = before.is_none_or(|c| !is_ident(c) && c != '.')
            && after.chars().next().is_none_or(|c| !is_ident(c));
        bounded && (is_use || after.trim_start().starts_with('('))
    })
}

#[test]
fn the_dispatcher_matcher_reads_every_path_and_import() {
    for line in [
        "let r = crate::inference(db, func);",
        "let r = crate::inference (db, func);",
        "let r = super::inference(db, func);",
        "let r = inference(db, func);",
        "use crate::inference;",
        "use crate::{inference, other};",
    ] {
        assert!(names_the_dispatcher(line), "line: {line:?}");
    }
    for line in [
        "let r = crate::inference_cyclic(db, func);",
        "let r = result.inference(db);",
        "// calls crate::inference(db, func) elsewhere",
        "/// the body under inference (JLS 6.6.1)",
        "let r = type_inference(db);",
    ] {
        assert!(!names_the_dispatcher(line), "line: {line:?}");
    }
}

/// Every query inside the inference graph reaches another body's inference
/// through the fixpoint query `inference_cyclic`, never the dispatcher
/// `inference`, whose LRU-bounded branch has no cycle recovery (ADR-0862).
/// `lib.rs` defines the dispatcher and the entry points outside the graph
/// that call it, and `tests.rs` holds tests, so neither is read.
#[test]
fn the_inference_graph_never_calls_the_dispatcher() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-infer/src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let offenders: Vec<String> = files
        .iter()
        .filter(|f| {
            f.file_name()
                .is_some_and(|n| n != "tests.rs" && n != "lib.rs")
        })
        .flat_map(|f| {
            let text = fs::read_to_string(f).expect("a UTF-8 source file");
            text.lines()
                .enumerate()
                .filter(|(_, line)| names_the_dispatcher(line))
                .map(|(i, line)| format!("{}:{}: {}", f.display(), i + 1, line.trim()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "inference-graph lines that call or import `inference`:\n{}",
        offenders.join("\n")
    );
}
