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
//! A `TypeDecl` that compared only its `type_index`, for example, would make
//! `type_decl` backdate past an edited `extends` clause.
//!
//! None of that is visible to any batch instrument: `vlie check` never mutates
//! an input, so a stale memo cannot be observed there. See the incremental
//! property tests in `vlie-analysis` for the runtime half of this defence, and
//! `project/specs/SPC-0110-salsa-query-database.md` for the rule.
//!
//! This test is the compile-time-ish half: a new hand-written impl has to be
//! added here deliberately, with a reason, rather than slipping in unnoticed.

use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};

use crate::rust_source::{each_level, generics_len, is_ident, read, rust_files, tokens, type_name};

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
        "LibraryBinaries",
        "holds a type-erased immutable archive reader; Arc::ptr_eq compares \
         the allocation that owns the stable view. Replacing the reader \
         always invalidates its dependent queries",
    ),
    (
        "LibrarySources",
        "holds a type-erased immutable source archive reader; Arc::ptr_eq \
         compares the allocation that owns the stable view. Replacing \
         the reader always invalidates its dependent queries",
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
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../crates")
}

/// The types that `stream` compares with themselves by hand, in every module
/// and macro body.
fn manual_partial_eq_targets(stream: TokenStream) -> Vec<String> {
    let mut found = Vec::new();
    each_level(stream, &mut |level| {
        for (at, token) in level.iter().enumerate() {
            if is_ident(Some(token), "impl") {
                found.extend(manual_partial_eq_target(&level[at + 1..]));
            }
        }
    });
    found
}

/// The type an `impl` whose header is at the start of `header` compares with
/// itself by hand: `Name` in `impl PartialEq for path::Name<'_>` and in
/// `impl PartialEq<Self> for Name`. A comparison with another type is no input
/// to backdating.
fn manual_partial_eq_target(header: &[TokenTree]) -> Option<String> {
    // The trait's path, behind the parameters of the `impl`.
    let mut rest = &header[generics_len(header)..];
    while !is_ident(rest.first(), "PartialEq") {
        let in_path = match rest.first()? {
            TokenTree::Ident(_) => true,
            TokenTree::Punct(punct) => punct.as_char() == ':',
            _ => false,
        };
        if !in_path || is_ident(rest.first(), "for") {
            return None;
        }
        rest = &rest[1..];
    }
    rest = &rest[1..];
    let (arguments, rest) = rest.split_at(generics_len(rest));
    // `-> impl PartialEq` names no type behind a `for`.
    if !is_ident(rest.first(), "for") {
        return None;
    }
    let target = type_name(&rest[1..])?;
    let same = match arguments.get(1..).and_then(type_name) {
        None => arguments.is_empty(),
        Some(other) => other == "Self" || other == target,
    };
    same.then_some(target)
}

/// Every spelling of a hand-written `PartialEq` for a type is found, and a
/// bound or a comparison with another type isn't taken for one.
#[test]
fn a_hand_written_partial_eq_is_found_however_its_header_is_written() {
    let targets = |text: &str| manual_partial_eq_targets(tokens(text).unwrap());
    for (text, expected) in [
        ("impl PartialEq for Plain {\n}", Some("Plain")),
        (
            "impl<'db, T> PartialEq\n    for Spread<'db, T>\nwhere\n    T: Eq,\n{\n}",
            Some("Spread"),
        ),
        (
            "impl<\n    // why it is generic\n    T: PartialEq,\n> std::cmp::PartialEq for Commented<T> {\n}",
            Some("Commented"),
        ),
        ("impl PartialEq<Self> for Named {\n}", Some("Named")),
        (
            "impl PartialEq<Named<'_>> for Named<'_> {\n}",
            Some("Named"),
        ),
        (
            "impl PartialEq for crate::kind::Pathed {\n}",
            Some("Pathed"),
        ),
        ("impl PartialEq /* by hand */ for Block {\n}", Some("Block")),
        (
            "impl /* a\n b */ PartialEq\nfor /* { */ Lines {\n}",
            Some("Lines"),
        ),
        (
            "impl PartialEq<Const<{ 1 }>>\n    for Const<{ 1 }>\n{\n}",
            Some("Const"),
        ),
        (
            "impl<const N: usize> PartialEq<Sized<{ N + 1 }>> for Sized<{ N + 1 }> {}",
            Some("Sized"),
        ),
        (
            "impl<F: Fn(u8) -> u8> PartialEq for Arrow<F> {}",
            Some("Arrow"),
        ),
        (
            "mod inner { fn f() { impl PartialEq for Local {} } }",
            Some("Local"),
        ),
        (
            "macro_rules! m { () => { impl PartialEq for Expanded {} } }",
            Some("Expanded"),
        ),
        ("impl<'a> PartialEq for &'a Borrowed {}", Some("Borrowed")),
        ("impl PartialEq<str> for Text {\n}", None),
        ("impl<T: PartialEq> Clone for Bounded<T> {\n}", None),
        (
            "impl<T: PartialEq<u8>>\n    Clone\n    for Bounded<T>\n{\n}",
            None,
        ),
        ("fn implicit() {}\n// impl PartialEq for Comment {\n", None),
        ("/* impl PartialEq for Comment {} */", None),
        ("const S: &str = \"impl PartialEq for Text {}\";", None),
        ("fn f() -> impl PartialEq<u8> { 1 }", None),
        ("impl PartialEq<Const<{ 1 }>> for Other<{ 1 }> {}", None),
        ("#[derive(PartialEq)]\nstruct Derived;", None),
    ] {
        assert_eq!(targets(text), Vec::from_iter(expected), "input: {text:?}");
    }
}

#[test]
fn hand_written_partial_eq_impls_are_reviewed() {
    let root = workspace_crates();
    let sources = rust_files(&root);
    assert!(
        !sources.is_empty(),
        "found no Rust sources under {:?}; the guard would pass vacuously",
        root
    );

    let mut found: Vec<(String, String)> = Vec::new();
    for path in &sources {
        // Test modules are not Salsa query outputs.
        if path
            .strip_prefix(&root)
            .expect("a file below the crate directory")
            .components()
            .any(|c| c.as_os_str() == "tests")
        {
            continue;
        }
        for name in manual_partial_eq_targets(read(path)) {
            found.push((name, path.display().to_string()));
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
         tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs with the reason it is safe.",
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
