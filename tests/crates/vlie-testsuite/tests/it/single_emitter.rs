// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One finding reaches the user once, whichever stages can see its condition
//! (REQ-1252, REQ-1283). The composition doesn't deduplicate findings, so a
//! condition that two stages report shows in a fixture's gold file as two
//! equal lines.

use std::collections::BTreeSet;
use std::path::Path;

use vlie_gold::layer::workspace_root;

/// The fixtures where the compiler itself reports one place more than once,
/// and Vlie with it.
const REPORTED_TWICE_BY_THE_COMPILER: [&str; 4] = [
    // javac checks `serialVersionUID` for `static final` and for being
    // constant.
    "java/31-serialization-rules/InvalidSerialVersionUid.java.gold",
    // javac attributes the class an anonymous class extends twice.
    "java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_argument.java.gold",
    "java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_expression_type.java.gold",
    // kotlinc reports each type parameter whose bound the call violates.
    "kotlin/10-type-inference/InferredTypeViolatesBounds_captured-type-violates-bound.kt.gold",
];

/// Whether `line` of a gold file's diagnostics is a finding's own line, which
/// starts with its code.
fn is_finding(line: &str) -> bool {
    line.split_once(' ').is_some_and(|(code, _)| {
        code.len() == 6
            && code.starts_with(['J', 'K'])
            && code[1..].bytes().all(|b| b.is_ascii_digit())
    })
}

/// Whether the diagnostics in the gold text `gold` list a finding twice for
/// one file: the same code, message, range and marked text.
fn repeats_a_finding(gold: &str) -> bool {
    let Some((_, diagnostics)) = gold.split_once("\n## Diagnostics\n") else {
        return false;
    };
    let mut seen = BTreeSet::new();
    for line in diagnostics.lines() {
        if is_finding(line) {
            if !seen.insert(line) {
                return true;
            }
        } else if !line.is_empty() && !line.starts_with(' ') {
            // A heading starts the findings of the next file.
            seen.clear();
        }
    }
    false
}

fn repeated_finding_gold_files(root: &Path) -> (usize, BTreeSet<String>) {
    let mut pending = vec![root.to_path_buf()];
    let mut repeated = BTreeSet::new();
    let mut read = 0;
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("fixture directory") {
            let path = entry.expect("fixture entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "gold") {
                read += 1;
                let gold = std::fs::read_to_string(&path).expect("gold file");
                if repeats_a_finding(&gold) {
                    let name = path.strip_prefix(root).expect("under the root");
                    repeated.insert(name.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    (read, repeated)
}

#[test]
fn no_fixture_reports_a_finding_twice() {
    let root = workspace_root().join("tests/diagnostics");
    let (read, repeated) = repeated_finding_gold_files(&root);
    assert!(read > 1000, "the fixtures moved: {read} gold files");
    let known: BTreeSet<String> = REPORTED_TWICE_BY_THE_COMPILER.map(str::to_owned).into();
    assert_eq!(repeated, known);
}

#[test]
fn a_repeated_finding_is_found_in_one_file_only() {
    let finding = "J08001    TypeMismatch    Text.  1:1..1:2  \"n\"";
    let gold = |rest: &str| format!("## Source\n{finding}\n{finding}\n## Diagnostics\n{rest}\n");
    assert!(repeats_a_finding(&gold(&format!("{finding}\n{finding}"))));
    assert!(!repeats_a_finding(&gold(finding)));
    assert!(!repeats_a_finding(&gold(&format!(
        "### a\n{finding}\n### b\n{finding}"
    ))));

    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("java/00-demo");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("Clean.java.gold"), gold(finding)).unwrap();
    std::fs::write(
        sub.join("Duplicate.java.gold"),
        gold(&format!("{finding}\n{finding}")),
    )
    .unwrap();
    let (read, repeated) = repeated_finding_gold_files(dir.path());
    assert_eq!(read, 2);
    assert_eq!(
        repeated,
        BTreeSet::from(["java/00-demo/Duplicate.java.gold".to_owned()])
    );
}
