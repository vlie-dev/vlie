// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! No fixpoint query is LRU-evicted (REQ-1065, BUG-0854).
//!
//! Salsa cannot tell the memo LRU eviction empties from the one a panicked
//! cycle head leaves, so a query that declares both `lru` and a cycle
//! function or initial value throws `PropagatedPanic` where no query
//! panicked. This test reads every `#[salsa::tracked(...)]` attribute in the
//! workspace's sources and fails on one that declares both.

use vlie_gold::layer::workspace_root;

use crate::sources;

fn find_fixpoint_lru_offenders(text: &str) -> (usize, Vec<String>) {
    let mut offenders = Vec::new();
    let mut fixpoints = 0;
    for (at, _) in text.match_indices("#[salsa::tracked(") {
        let attribute = &text[at..];
        let end = attribute.find(")]\n").map_or(attribute.len(), |e| e + 2);
        let attribute = &attribute[..end];
        let fixpoint = attribute.contains("cycle_fn") || attribute.contains("cycle_initial");
        fixpoints += usize::from(fixpoint);
        if fixpoint && attribute.contains("lru") {
            offenders.push(attribute.replace('\n', " "));
        }
    }
    (fixpoints, offenders)
}

#[test]
fn a_fixpoint_query_declares_no_lru() {
    let mut offenders = Vec::new();
    let mut fixpoints = 0;
    for file in &sources::crate_sources(|_| false) {
        let text = sources::read(file);
        let (count, found) = find_fixpoint_lru_offenders(&text);
        fixpoints += count;
        for attr in found {
            offenders.push(format!("{}: {attr}", file.display()));
        }
    }
    assert!(fixpoints > 0, "no source declares a fixpoint query");
    assert!(
        offenders.is_empty(),
        "fixpoint queries that declare lru:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn a_fixpoint_query_with_lru_is_rejected() {
    let source = "\
#[salsa::tracked(lru = 64)]
fn ok_lru() {}
#[salsa::tracked(cycle_fn = recover)]
fn ok_cycle() {}
#[salsa::tracked(lru = 64, cycle_fn = recover)]
fn bad_cycle_fn() {}
#[salsa::tracked(
    cycle_initial = init,
    lru = 32
)]
fn bad_cycle_initial() {}
";
    let (fixpoints, offenders) = find_fixpoint_lru_offenders(source);
    assert_eq!(fixpoints, 3);
    assert_eq!(offenders.len(), 2, "{offenders:?}");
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
    let infer_root = workspace_root().join("crates/infer");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&infer_root).expect("crates/infer is readable") {
        let src = entry.expect("a crates/infer entry").path().join("src");
        if src.is_dir() {
            files.extend(sources::rust_files(&src, |_| false));
        }
    }
    let dispatcher_root = infer_root.join("vlie-inference-bodies/src/lib.rs");
    let offenders: Vec<String> = files
        .iter()
        .filter(|f| *f != &dispatcher_root && f.file_name().is_some_and(|n| n != "tests.rs"))
        .flat_map(|f| {
            let text = sources::read(f);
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
