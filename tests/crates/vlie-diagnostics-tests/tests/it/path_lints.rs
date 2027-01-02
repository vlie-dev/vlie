// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_diagnostics::{LevelTable, PathGlobs, PathLints, PathOverride, PathSettings};

fn globs(patterns: &[&str]) -> PathGlobs {
    PathGlobs::compile(patterns.iter().map(|&p| p.to_owned()).collect()).unwrap()
}

fn lints(root: &str, prefix: &str, exclude: &[&str], files: &[&[&str]]) -> PathLints {
    let overrides = files
        .iter()
        .enumerate()
        .map(|(index, files)| PathOverride {
            files: globs(files),
            levels: Arc::new(LevelTable {
                rules: BTreeMap::from([(index.to_string(), None)]),
                ..LevelTable::default()
            }),
        })
        .collect();
    PathLints::new(root.into(), prefix.into(), globs(exclude), overrides)
}

#[test]
fn globs_cross_directories_only_with_a_double_star() {
    let set = globs(&["**/generated/**", "src/*.java", "**/*Test.kt"]);
    for path in ["generated/A.java", "a/b/generated/c/A.kt", "src/A.java"] {
        assert!(set.is_match(path), "{path}");
    }
    assert!(set.is_match("ATest.kt") && set.is_match("a/b/ATest.kt"));
    for path in ["src/a/A.java", "generatedx/A.java", "a/ATest.java"] {
        assert!(!set.is_match(path), "{path}");
    }
    assert!(!globs(&["src/**"]).is_match("SRC/A.java"));
}

/// Salsa keeps the checks of a configuration that compares equal, so
/// globs that can match other paths must not.
#[test]
fn globs_are_equal_only_with_the_same_patterns() {
    let base = globs(&["src/**", "gen/*.kt"]);
    assert_eq!(base, globs(&["src/**", "gen/*.kt"]));
    for other in [
        &["src/**"][..],
        &["src/*", "gen/*.kt"],
        &["src/**", "gen/*.java"],
        &["src/**", "gen/*.kt", "lib/**"],
    ] {
        assert_ne!(base, globs(other), "{other:?}");
    }
    assert_eq!(PathGlobs::default(), globs(&[]));
}

#[test]
fn a_pattern_that_can_match_nothing_is_rejected() {
    for bad in [
        "",
        "/src/**",
        "./src/**",
        "../lib/**",
        "a/../b",
        "src/[",
        "{a",
    ] {
        let error = PathGlobs::compile(vec!["ok/**".to_owned(), bad.to_owned()]).unwrap_err();
        assert_eq!(error.glob, bad);
        assert!(!error.reason.is_empty(), "{bad}");
    }
}

/// Each pattern can be valid while the set of them is more than the matcher
/// holds, which names no single pattern.
#[test]
fn a_set_too_large_to_match_is_rejected() {
    let error = PathGlobs::compile(vec!["?".repeat(300_000)]).unwrap_err();
    assert!(!error.reason.is_empty());
    assert!(PathGlobs::compile(vec!["?".repeat(60)]).is_ok());
}

#[test]
fn a_backslash_escapes_what_follows_it() {
    let set = globs(&[r"a\*.java", "{b,c}/[xy]?.kt"]);
    assert!(set.is_match("a*.java") && !set.is_match("ab.java"));
    for path in ["b/x1.kt", "c/yz.kt"] {
        assert!(set.is_match(path), "{path}");
    }
    for path in ["d/x1.kt", "b/z1.kt", "b/x/.kt", "b/x.kt"] {
        assert!(!set.is_match(path), "{path}");
    }
}

#[test]
fn globs_are_relative_to_the_root_and_its_prefix() {
    let at_root = lints("/w", "", &["src/test/**"], &[]);
    let excluded = PathSettings::Excluded;
    assert_eq!(at_root.settings_for("/w/src/test/A.java"), excluded);
    for outside in [
        "/w/src/main/A.java",
        "/w/app/src/test/A.java",
        "/wider/src/test/A.java",
        "/src/test/A.java",
    ] {
        assert_eq!(at_root.settings_for(outside), PathSettings::Unmatched);
    }
    // The file sits in a folder above the workspace.
    let above = lints("/w/app", "app", &["app/src/test/**"], &[]);
    assert_eq!(above.settings_for("/w/app/src/test/A.java"), excluded);
    assert_eq!(
        lints("", "", &["src/**"], &[]).settings_for("src/A.java"),
        excluded
    );
}

#[test]
fn matching_entries_keep_file_order_and_exclusion_wins() {
    let lints = lints(
        "/w",
        "",
        &["gen/**"],
        &[&["**/*.java"], &["**/*.kt"], &["**"]],
    );
    let PathSettings::Overridden(entries) = lints.settings_for("/w/src/A.java") else {
        panic!("two entries match");
    };
    let named: Vec<_> = entries.iter().flat_map(|e| e.rules.keys()).collect();
    assert_eq!(named, ["0", "2"]);
    assert_eq!(lints.settings_for("/w/gen/A.java"), PathSettings::Excluded);
}

#[test]
fn settings_that_name_no_file_ignore_their_folder() {
    assert_eq!(lints("/a", "", &[], &[]), lints("/b", "c", &[], &[]));
    assert_ne!(lints("/a", "", &["x"], &[]), lints("/b", "", &["x"], &[]));
}

#[test]
fn settings_with_an_exclusion_or_an_entry_are_not_empty() {
    assert!(lints("/w", "", &[], &[]).is_empty());
    assert!(PathLints::default().is_empty());
    assert!(!lints("/w", "", &["x"], &[]).is_empty());
    let entry = lints("/w", "", &[], &[&["x"]]);
    assert!(!entry.is_empty());
    assert_eq!(entry.overrides().len(), 1);
    assert!(globs(&[]).is_empty() && !globs(&["x"]).is_empty());
}
