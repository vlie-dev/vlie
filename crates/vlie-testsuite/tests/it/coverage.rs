// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The coverage test: each condition a theme specification lists for a code's
//! rule has a fixture that targets it (REQ-9433, REQ-9440, ADR-0407).
//!
//! A theme specification under `project/specs/` lists a code's conditions in a
//! `### Conditions` table, one row per code and condition. A fixture targets a
//! condition through the word after the code in its annotation, or through a
//! `//! tests: CODE condition` line when it expects no diagnostic, as a near
//! miss does. The test fails, naming each, on a listed condition no fixture
//! targets and on a fixture that names a condition its code's list doesn't
//! have. A code with no list isn't checked yet; its theme gains one as the
//! theme's work lands.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use vlie_common::DiagnosticKind;
use vlie_gold::FixtureHeader;
use vlie_gold::annotations::parse_annotations;
use vlie_gold::layer::{collect_fixtures, workspace_root};

/// A code and one condition of its rule.
type Condition = (String, String);

/// Every condition the theme specifications list, with the specification each
/// came from.
fn listed_conditions(root: &Path) -> BTreeMap<Condition, PathBuf> {
    let mut listed = BTreeMap::new();
    let specs = root.join("project/specs");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&specs)
        .expect("reading project/specs")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("SPC-1") && name.ends_with(".md"))
        })
        .collect();
    files.sort();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("reading a theme specification");
        let mut in_conditions = false;
        for line in text.lines() {
            if line.starts_with('#') {
                in_conditions = line.trim() == "### Conditions";
                continue;
            }
            if !in_conditions {
                continue;
            }
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            // `| `CODE` | `condition` | ... |` splits into "", code, condition, ...
            if cells.len() < 3 {
                continue;
            }
            let (Some(code), Some(condition)) = (backticked(cells[1]), backticked(cells[2])) else {
                continue;
            };
            listed.insert((code.to_string(), condition.to_string()), path.clone());
        }
    }
    listed
}

/// The text inside a cell written as `` `text` ``.
fn backticked(cell: &str) -> Option<&str> {
    cell.strip_prefix('`')?.strip_suffix('`')
}

/// Every condition the diagnostics fixtures target, with the fixtures that
/// target each.
fn targeted_conditions(root: &Path) -> BTreeMap<Condition, Vec<PathBuf>> {
    let mut targeted: BTreeMap<Condition, Vec<PathBuf>> = BTreeMap::new();
    for fixture in collect_fixtures(&root.join("tests/diagnostics")) {
        let source = vlie_gold::read_fixture(&fixture).expect("reading a fixture");
        let mut named: Vec<Condition> = Vec::new();
        if let Ok(expectations) = parse_annotations(&source) {
            named.extend(
                expectations
                    .into_iter()
                    .filter_map(|e| e.condition.map(|condition| (e.code, condition))),
            );
        }
        if let Ok(header) = FixtureHeader::parse(&source) {
            named.extend(header.tests);
        }
        let relative = fixture.strip_prefix(root).unwrap_or(&fixture).to_path_buf();
        for condition in named {
            targeted
                .entry(condition)
                .or_default()
                .push(relative.clone());
        }
    }
    targeted
}

#[test]
fn every_listed_condition_has_a_fixture() {
    let root = workspace_root();
    let listed = listed_conditions(root);
    let targeted = targeted_conditions(root);
    let codes: BTreeSet<&str> = DiagnosticKind::ALL.iter().map(|k| k.code()).collect();
    let listed_codes: BTreeSet<&str> = listed.keys().map(|(code, _)| code.as_str()).collect();

    let mut problems = Vec::new();
    for ((code, condition), spec) in &listed {
        let spec = spec.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        if !codes.contains(code.as_str()) {
            problems.push(format!("{spec} lists {code}, which no descriptor defines"));
        } else if !targeted.contains_key(&(code.clone(), condition.clone())) {
            problems.push(format!(
                "{code} {condition} ({spec}) has no fixture that targets it"
            ));
        }
    }
    for ((code, condition), fixtures) in &targeted {
        if listed_codes.contains(code.as_str())
            && !listed.contains_key(&(code.clone(), condition.clone()))
        {
            for fixture in fixtures {
                problems.push(format!(
                    "{} names {code} {condition}, which its theme specification doesn't list",
                    fixture.display()
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
