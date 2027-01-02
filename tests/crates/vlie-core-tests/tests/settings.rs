// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The shared values of settings: what an unset one is, and how the word for
//! a set one reads.

use vlie_test_support as _;

use vlie_core::config_defaults::{
    ANALYSIS_JOBS, DIET_TREES, ExtractLocalOptions, LINT_ENABLED, LINT_GENERATED, MEMO_SCALE,
    MEMORY_LIMIT_MIB, RenameOptions, SCRIPT_DEADLINE_SECONDS, SCRIPT_HEAP_MIB, SCRIPT_TICKS,
    STARLARK_RULE_DIRS,
};
use vlie_core::{AliasImports, IndentStyle, MemoBudget, StaticImports};

#[test]
fn an_import_setting_reads_its_own_words_alone() {
    assert_eq!(StaticImports::parse("last"), Some(StaticImports::Last));
    assert_eq!(StaticImports::parse("first"), Some(StaticImports::First));
    assert_eq!(AliasImports::parse("sorted"), Some(AliasImports::Sorted));
    assert_eq!(AliasImports::parse("last"), Some(AliasImports::Last));
    for word in ["", "Last", "LAST", " last", "lasts"] {
        assert_eq!(StaticImports::parse(word), None, "{word:?}");
        assert_eq!(AliasImports::parse(word), None, "{word:?}");
    }
    // Each setting has a word that the other doesn't know.
    assert_eq!(StaticImports::parse("sorted"), None);
    assert_eq!(AliasImports::parse("first"), None);
}

/// The defaults that the configuration specification gives.
#[test]
fn an_unset_setting_has_the_documented_default() {
    assert_eq!(StaticImports::default(), StaticImports::Last);
    assert_eq!(AliasImports::default(), AliasImports::Sorted);
    assert_eq!(IndentStyle::default(), IndentStyle::Spaces);
    assert_eq!(
        RenameOptions::default(),
        RenameOptions {
            rename_accessors: true,
            rename_in_strings_and_comments: false,
        }
    );
    assert_eq!(
        ExtractLocalOptions::default(),
        ExtractLocalOptions {
            replace_all_occurrences: false,
            declare_final: true,
            use_var: true,
        }
    );
}

/// Shared configuration defaults agree with SPC-0770.
#[test]
fn shared_defaults_match_the_configuration_contract() {
    assert_eq!((LINT_ENABLED, LINT_GENERATED), (true, false));
    assert_eq!((ANALYSIS_JOBS, MEMO_SCALE, DIET_TREES), (0, 1, 1024));
    assert_eq!(STARLARK_RULE_DIRS, &[".vlie/rules"]);
    assert_eq!(
        (SCRIPT_TICKS, SCRIPT_HEAP_MIB, SCRIPT_DEADLINE_SECONDS),
        (10_000_000, 64, 60)
    );
}

/// A server stays below 2 GB of resident memory, and the setting counts in
/// MiB.
#[test]
fn the_default_memory_limit_is_the_largest_below_two_gigabytes() {
    let bytes = |mib: usize| mib as u64 * 1024 * 1024;
    assert!(bytes(MEMORY_LIMIT_MIB) < 2_000_000_000);
    assert!(bytes(MEMORY_LIMIT_MIB + 1) > 2_000_000_000);
}

/// `(threads, scale, base, per_worker, capacity)`.
#[test]
fn a_pool_sizes_a_memo_for_its_workers_and_leaves_a_declared_size_alone() {
    for (threads, scale, base, per_worker, expected) in [
        // The declared size has room for every worker.
        (8, 1, 64, 4, None),
        (16, 1, 64, 4, None),
        // One worker more than the declared size has room for.
        (17, 1, 64, 4, Some(68)),
        (8, 2, 64, 4, Some(128)),
        (17, 3, 64, 4, Some(204)),
        // A scale of zero is no scale.
        (8, 0, 64, 4, None),
        (17, 0, 64, 4, Some(68)),
        (0, 1, 64, 4, None),
        (8, 1, 64, 0, None),
        (usize::MAX, 2, 64, 4, Some(usize::MAX)),
        (1, usize::MAX, 64, 4, Some(usize::MAX)),
    ] {
        assert_eq!(
            MemoBudget::Pool { threads, scale }.capacity(base, per_worker),
            expected,
            "{threads} threads, scale {scale}, lru {base}, {per_worker} each"
        );
    }
}

#[test]
fn a_restore_also_sets_the_declared_size() {
    let restore = MemoBudget::Restore {
        threads: 8,
        scale: 1,
    };
    assert_eq!(restore.capacity(64, 4), Some(64));
    assert_eq!(restore.capacity(16, 4), Some(32));
}

/// Salsa reads a capacity of 0 as unbounded.
#[test]
fn a_flush_keeps_one_memo() {
    for base in [0, 1, 1024] {
        assert_eq!(MemoBudget::Flush.capacity(base, 8), Some(1), "{base}");
    }
}
