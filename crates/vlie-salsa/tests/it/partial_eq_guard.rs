// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Guard: hand-written `PartialEq` on a type that reaches a Salsa query.
//!
//! Salsa **backdates on `PartialEq`**: when a tracked query re-executes and its
//! new value compares equal to the old, dependents keep their memos. That makes
//! `PartialEq` a correctness-relevant impl on any type crossing a query
//! boundary, and a "proxy" comparison — collection lengths, an index, any
//! summary — silently suppresses invalidation after a real change.
//!
//! Five such impls have been found in this workspace. Four were replaced with
//! derives during the salsa 0.28 migration; the fifth (`TypeDecl`,
//! comparing only a `type_index`) was a **live correctness bug** that made
//! `type_decl` backdate past an edited `extends` clause, and it was found only
//! because a new memo was built on top of it.
//!
//! None of that is visible to any batch instrument: `vlie check` never mutates
//! an input, so a stale memo cannot be observed there. See the incremental
//! property tests in `vlie-analysis` for the runtime half of this defence, and
//! `project/specs/SPC-0110-salsa-query-database.md` for the rule.
//!
//! This test is the compile-time-ish half: a new hand-written impl has to be
//! added here deliberately, with a reason, rather than slipping in unnoticed.

use std::fs;
use std::path::{Path, PathBuf};

/// Hand-written `impl PartialEq` that have been reviewed for backdating safety.
///
/// Adding an entry is a claim that the comparison distinguishes every change
/// Salsa must propagate. Prefer `#[derive(PartialEq)]`, which is structural by
/// construction; reach for a manual impl only when a field genuinely cannot be
/// compared structurally, and say why here.
const REVIEWED: &[(&str, &str)] = &[
    (
        "TypeDecl",
        "holds a member cache built from its kind; compares `type_index` and \
         the kind structurally and leaves out only the cache, which the kind \
         determines, so equal declarations backdate and changed ones don't",
    ),
    (
        "Constant",
        "holds `f32` and `f64`, which are not `Eq`; compares them by their \
         bits, which is stricter than value equality, so any changed constant \
         compares unequal and nothing is backdated wrongly",
    ),
    (
        "FieldConstant",
        "a plugin field's constant, which holds `f32` and `f64`, which are not \
         `Eq`; compares them by their bits as `Constant` does, which is \
         stricter than value equality, so any changed constant compares \
         unequal and nothing is backdated wrongly",
    ),
    (
        "Persisted",
        "holds a type-erased `Arc<dyn PersistedReader>` store reader, so \
         structural comparison is not derivable; compares the content hash, \
         table mask, and `Arc::ptr_eq`, which is sound (same allocation \
         implies same reader) and errs toward re-running when the store is \
         attached again",
    ),
    (
        "SharedContent",
        "holds a type-erased `Arc<dyn SharedArtifacts>` slot in the daemon \
         interner, so structural comparison is not derivable; compares \
         `content_hash`, `language`, and `Arc::ptr_eq`, which is sound (same \
         allocation and key imply the same content-addressed slot) and errs \
         toward re-running when re-interned under a new allocation",
    ),
    (
        "LazyText",
        "holds a type-erased `Arc<dyn TextLoader>` and a `OnceLock` cache \
         populated only with text verified to hash to `expected_hash`; \
         compares `expected_hash` and `Arc::ptr_eq` on the shared slot, which \
         is sound (same slot and hash observe one verified text) and errs \
         toward re-running whenever replaced by a new slot or loaded text",
    ),
    (
        "IndexIdentity",
        "keys the process-local merged and source-set caches, never a Salsa \
         result. Equality and hashing use the same immutable index allocation. \
         The key owns its Arc, preventing address reuse, so a replacement \
         can cause a cache miss but cannot reuse a stale view",
    ),
    (
        "UnitIndex",
        "holds an `fst::Map`, which has no `PartialEq`; compares the sorted \
         symbols the map is built from, which is sound because the map is a \
         pure function of them",
    ),
    (
        "PathGlobs",
        "holds a compiled `globset::GlobSet`, which has no `PartialEq`; \
         compares the patterns the set is compiled from, in order, which is \
         sound because every set is compiled from them with the same options, \
         so a change to what a path matches changes the patterns",
    ),
    (
        "BitSet",
        "a dataflow state that counts the nodes a comparison visits, which a \
         derive can't do and the body-scaling gate measures; compares the \
         width and every bit of the canonical tree, skipping only a subtree \
         both sets share by pointer, so any changed bit compares unequal",
    ),
    (
        "ExpandedAliasType",
        "an Arc-shared DAG representing an expanded Kotlin typealias that may \
         have exponentially many paths (such as 2^30-leaf doubling chains); \
         compares every variant and field structurally with an explicit \
         worklist memoized by pointer pair, skipping only pairs already \
         proven equal or identical by pointer, so any structural change \
         compares unequal while staying linear in unique DAG nodes",
    ),
];

fn workspace_crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/ is the parent of this crate")
        .to_path_buf()
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // `target/` can appear under a crate directory; never walk it.
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The type name in `impl ... PartialEq for <Name>`, if the line is one.
fn manual_partial_eq_target(line: &str) -> Option<&str> {
    let line = line.trim_start();
    if !line.starts_with("impl") {
        return None;
    }
    let rest = line.split_once("PartialEq for ")?.1;
    let name = rest
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .find(|s| !s.is_empty())?;
    Some(name)
}

#[test]
fn hand_written_partial_eq_impls_are_reviewed() {
    let mut sources = Vec::new();
    rust_sources(&workspace_crates(), &mut sources);
    assert!(
        !sources.is_empty(),
        "found no Rust sources under {:?}; the guard would pass vacuously",
        workspace_crates()
    );

    let mut found: Vec<(String, String)> = Vec::new();
    for path in &sources {
        // Test modules are not Salsa query outputs.
        if path.components().any(|c| c.as_os_str() == "tests") {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        for line in text.lines() {
            if let Some(name) = manual_partial_eq_target(line) {
                found.push((name.to_string(), path.display().to_string()));
            }
        }
    }

    let unreviewed: Vec<&(String, String)> = found
        .iter()
        .filter(|(name, _)| !REVIEWED.iter().any(|(r, _)| r == name))
        .collect();

    assert!(
        unreviewed.is_empty(),
        "hand-written `impl PartialEq` found on {} type(s) not listed in REVIEWED:\n{}\n\n\
         Salsa backdates on `PartialEq`, so a comparison that misses a change \
         suppresses invalidation of every dependent memo — a defect no batch \
         test can observe. Prefer `#[derive(PartialEq)]`. If a manual impl is \
         genuinely required, add it to REVIEWED in \
         crates/vlie-salsa/tests/it/partial_eq_guard.rs with the reason it is safe.",
        unreviewed.len(),
        unreviewed
            .iter()
            .map(|(n, p)| format!("  - {n}  ({p})"))
            .collect::<Vec<_>>()
            .join("\n")
    );

    // A stale allowlist is its own hazard: an entry left behind after the impl
    // is deleted quietly re-permits the name for a future type.
    for (name, _) in REVIEWED {
        assert!(
            found.iter().any(|(f, _)| f == name),
            "REVIEWED lists `{name}`, but no hand-written `impl PartialEq` for it \
             exists any more — remove the entry"
        );
    }
}
