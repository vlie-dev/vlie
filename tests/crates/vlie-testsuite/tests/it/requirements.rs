// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The requirement-per-code test: every Java error code has a requirement in
//! force that states when it fires (REQ-9725, ADR-0393 step 1).
//!
//! A requirement states a code when its body names the code, as
//! `J05014 DuplicateRecordComponent`. A requirement that is withdrawn or
//! superseded is no longer in force, so it states nothing. The test fails,
//! naming each code, when no requirement in force names a Java code whose
//! descriptor makes it an error by default, other than Vlie's own failures.
//!
//! A second test reads the front matter of every specification, which links
//! the specification to the requirements it states.

use std::collections::BTreeSet;

use vlie_diagnostics::{Counterpart, DiagnosticKind, Severity};
use vlie_gold::layer::workspace_root;

use crate::markdown::java_codes;

/// Every code each requirement in force names in its body.
///
/// Requirements live in grouped topic files under `project/requirements/<topic>.md`
/// (`artifact: requirements`), where each requirement is a `## REQ-NNNN` section
/// carrying `- status: ...` lines.
fn codes_stated_in_body(body: &str) -> BTreeSet<String> {
    let mut stated = BTreeSet::new();
    for section in split_requirement_sections(body) {
        let in_force = !section
            .lines()
            .any(|l| matches!(l.trim(), "- status: withdrawn" | "- status: superseded"));
        if in_force {
            stated.extend(java_codes(section).map(|(_, code)| code.to_owned()));
        }
    }
    stated
}

fn codes_stated() -> BTreeSet<String> {
    let dir = workspace_root().join("project/requirements");
    let mut stated = BTreeSet::new();
    let entries = std::fs::read_dir(&dir).unwrap();
    for entry in entries {
        let path = entry.unwrap().path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".md") || name == "README.md" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let (front, body) = split_front_matter(&text);
        assert!(
            front.lines().any(|l| l.trim() == "artifact: requirements"),
            "{} isn't a requirements file",
            path.display()
        );
        stated.extend(codes_stated_in_body(body));
    }
    stated
}

/// The `REQ-NNNN` numbers `text` names.
fn requirement_ids(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|word| word.starts_with("REQ-"))
}

/// Why the specification `text` in the file `name` has no usable front matter:
/// it names another specification, or a requirement that isn't `known`.
fn specification_problems(name: &str, text: &str, known: &BTreeSet<String>) -> Vec<String> {
    let (front, _) = split_front_matter(text);
    let mut problems = Vec::new();
    let id = name.get(..8).unwrap_or(name);
    for line in [format!("id: {id}"), "artifact: spec".to_owned()] {
        if !front.lines().any(|l| l == line) {
            problems.push(format!("{name}: no `{line}` line in its front matter"));
        }
    }
    if !front.lines().any(|l| l.starts_with("states:")) {
        problems.push(format!("{name}: its front matter states no requirement"));
    }
    for stated in requirement_ids(front) {
        if !known.contains(stated) {
            problems.push(format!("{name}: states {stated}, which no file declares"));
        }
    }
    problems
}

/// Splits a grouped requirements document body into individual `## REQ-...` sections.
fn split_requirement_sections(body: &str) -> Vec<&str> {
    let mut starts = Vec::new();
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        if line.starts_with("## REQ-") {
            starts.push(offset);
        }
        offset += line.len();
    }
    starts
        .iter()
        .enumerate()
        .map(|(i, &start)| {
            let end = starts.get(i + 1).copied().unwrap_or(body.len());
            &body[start..end]
        })
        .collect()
}

/// The YAML front matter between the opening and closing `---`, and the
/// body after it.
fn split_front_matter(text: &str) -> (&str, &str) {
    let Some(rest) = text.strip_prefix("---\n") else {
        return ("", text);
    };
    match rest.find("\n---\n") {
        Some(end) => (&rest[..end], &rest[end + 5..]),
        None => ("", text),
    }
}

fn missing_java_error_requirements(stated: &BTreeSet<String>) -> Vec<&'static str> {
    DiagnosticKind::ALL
        .iter()
        .filter(|kind| kind.code().starts_with('J'))
        .filter(|kind| kind.default_severity() == Severity::Error)
        // Vlie's own failures, such as an internal error, state no Java rule.
        .filter(|kind| kind.counterpart() != Counterpart::VlieOnly)
        .map(|kind| kind.code())
        .filter(|code| !stated.contains(*code))
        .collect()
}

#[test]
fn every_java_error_code_has_a_requirement() {
    let stated = codes_stated();
    let missing = missing_java_error_requirements(&stated);
    assert!(
        missing.is_empty(),
        "{} Java error codes have no requirement in force that names them:\n    {}",
        missing.len(),
        missing.join("\n    ")
    );
}

/// Each Markdown file of the directory `dir` below the workspace root, by
/// name, with its text.
fn markdown_files(dir: &str) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(workspace_root().join(dir)).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "md") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            files.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
    assert!(!files.is_empty(), "{dir} holds no Markdown file");
    files
}

#[test]
fn every_specification_states_its_requirements_in_its_front_matter() {
    let known: BTreeSet<String> = markdown_files("project/requirements")
        .iter()
        .flat_map(|(_, text)| text.lines())
        .filter_map(|line| line.strip_prefix("## "))
        .flat_map(requirement_ids)
        .map(str::to_owned)
        .collect();
    let problems: Vec<String> = markdown_files("project/specs")
        .iter()
        .flat_map(|(name, text)| specification_problems(name, text, &known))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Front matter wrapped as prose has no delimiter line, so nothing in it is
/// read.
#[test]
fn front_matter_that_cannot_be_read_is_a_problem() {
    let known = BTreeSet::from(["REQ-0001".to_owned()]);
    let problems = |text: &str| specification_problems("SPC-0001-a.md", text, &known).len();
    let whole = "---\nid: SPC-0001\nartifact: spec\nstates: [REQ-0001]\n---\n\n# A\n";
    assert_eq!(problems(whole), 0);
    assert_eq!(problems(&whole.replace("0001]", "0002]")), 1);
    assert_eq!(problems(&whole.replace("SPC-0001", "SPC-0002")), 1);
    assert_eq!(problems(&whole.replace('\n', " ")), 3);
}

fn check_test_links_in_text(
    root: &std::path::Path,
    name: &str,
    text: &str,
) -> (usize, usize, Vec<String>) {
    let mut missing = Vec::new();
    let mut requirements_with_tests = 0usize;
    let mut total_paths = 0usize;
    let mut cursor = text;
    while let Some(pos) = cursor.find("- tests:") {
        let after = &cursor[pos + "- tests:".len()..];
        let Some(open) = after.find('[') else {
            break;
        };
        let after_open = &after[open + 1..];
        let Some(close) = after_open.find(']') else {
            missing.push(format!("{name}: unclosed `- tests: [` list"));
            break;
        };
        let inner = &after_open[..close];
        if !inner.trim().is_empty() {
            requirements_with_tests += 1;
        }
        for raw in inner.split(',') {
            let token = raw.trim().trim_matches('`');
            if token.is_empty() {
                continue;
            }
            total_paths += 1;
            if !root.join(token).exists() {
                missing.push(format!("{name}: {token}"));
            }
        }
        cursor = &after_open[close + 1..];
    }
    (requirements_with_tests, total_paths, missing)
}

/// Every `- tests: [...]` path across `project/requirements/*.md` must
/// resolve to an existing file or directory in the repository.
#[test]
fn every_requirement_test_link_exists() {
    let root = workspace_root();
    let mut missing = Vec::new();
    let mut requirements_with_tests = 0usize;
    let mut total_paths = 0usize;
    for (name, text) in markdown_files("project/requirements") {
        if name == "README.md" {
            continue;
        }
        let (reqs, paths, errs) = check_test_links_in_text(root, &name, &text);
        requirements_with_tests += reqs;
        total_paths += paths;
        missing.extend(errs);
    }
    assert!(
        requirements_with_tests >= 2750,
        "expected at least 2,750 requirements with `- tests:`, found {requirements_with_tests}"
    );
    assert!(
        total_paths >= 10000,
        "unexpectedly few test paths: {total_paths}"
    );
    assert!(
        missing.is_empty(),
        "{} requirement `- tests:` entries point to missing paths:\n    {}",
        missing.len(),
        missing.join("\n    ")
    );
}

#[test]
fn missing_or_unclosed_test_links_and_inactive_requirements_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("present.rs"), "").unwrap();

    let text = "\
## REQ-0001
- tests: [present.rs, missing.rs]

## REQ-0002
- tests: [present.rs
";
    let (reqs, paths, missing) = check_test_links_in_text(dir.path(), "demo.md", text);
    assert_eq!(reqs, 1);
    assert_eq!(paths, 2);
    assert_eq!(
        missing,
        vec!["demo.md: missing.rs", "demo.md: unclosed `- tests: [` list",]
    );

    let body = "\
## REQ-0001
- status: approved
Reports J05014 DuplicateRecordComponent.

## REQ-0002
- status: withdrawn
Reports J05015 Other.

## REQ-0003
- status: superseded
Reports J05016 Third.
";
    let stated = codes_stated_in_body(body);
    assert_eq!(stated, BTreeSet::from(["J05014".into()]));
    let missing_reqs = missing_java_error_requirements(&stated);
    assert!(!missing_reqs.contains(&"J05014"));
    assert!(missing_reqs.contains(&"J06004"));
}

/// REQ-7032 and REQ-7426: release builds use the portable distribution profile.
#[test]
fn distribution_profile_is_portable_and_uses_fat_lto() {
    let root = workspace_root();
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let config: toml::Value = toml::from_str(&manifest).unwrap();
    let profile = &config["profile"]["dist"];
    assert_eq!(profile["lto"].as_str(), Some("fat"));
    assert_eq!(profile["codegen-units"].as_integer(), Some(1));
    let workflow =
        std::fs::read_to_string(root.join(".github/workflows/release-build.yml")).unwrap();
    for package in ["vlie", "vlied"] {
        assert!(workflow.contains(&format!("--profile dist -p {package} --target")));
    }
    let cargo_config = std::fs::read_to_string(root.join(".cargo/config.toml")).unwrap();
    for text in [&manifest, &workflow, &cargo_config] {
        assert!(!text.contains("target-cpu=native"));
        assert!(!text.contains("target-cpu native"));
    }
}
