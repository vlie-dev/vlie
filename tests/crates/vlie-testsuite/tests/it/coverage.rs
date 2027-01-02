// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The coverage test: each condition a theme specification lists for a code's
//! rule has a fixture that targets it (REQ-3435, REQ-9433, REQ-9440).
//!
//! A theme specification under `project/specs/` lists a code's conditions in a
//! `### Conditions` table, one row per code, condition and kind. A fixture targets a
//! condition through the word after the code in its annotation, or through a
//! `//! tests: CODE condition` line when it expects no diagnostic, as a near
//! miss does. The test fails, naming each, on a listed condition no fixture
//! targets and on a fixture that names a condition its code's list doesn't
//! have. Tables with a Kind column also check each descriptor's owed kinds,
//! exemption reasons and required header targets.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use vlie_diagnostics::{Counterpart, DiagnosticKind, Severity};
use vlie_gold::FixtureHeader;
use vlie_gold::annotations::parse_annotations;
use vlie_gold::layer::{collect_fixtures, workspace_root};

/// A code and one condition of its rule.
type Condition = (String, String);

const COMMON_KINDS: &[&str] = &["fires", "near-miss", "unknown", "gate", "binary"];
const OTHER_KINDS: &[&str] = &["recovery", "configured", "suppressed"];

struct Row {
    code: String,
    condition: Option<String>,
    kind: Option<String>,
    reason: String,
}

/// The rows of the `### Conditions` tables in `text`: the tables under that
/// heading whose first column is `Code`.
///
/// A table without a `Kind` column may state in a row whose condition is a
/// dash why a kind can't apply, which lists no condition.
///
/// # Errors
///
/// Fails, naming the row, when its code or, without a `Kind` column, its
/// condition isn't quoted, because the condition would be left unchecked.
fn parse_conditions(text: &str) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    let mut in_conditions = false;
    // Whether the table around the line has a `Kind` column, once its header
    // says that it lists conditions.
    let mut table: Option<bool> = None;
    for line in text.lines() {
        if line.starts_with('#') {
            in_conditions = line.trim() == "### Conditions";
        }
        if !in_conditions || !line.starts_with('|') {
            table = None;
            continue;
        }
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        let cell = |index: usize| cells.get(index).copied().unwrap_or_default();
        if cell(1) == "Code" {
            table = Some(cell(3) == "Kind");
            continue;
        }
        let Some(typed) = table else { continue };
        if line.trim_matches(['|', '-', ':', ' ']).is_empty() {
            continue;
        }
        let code = backticked(cell(1)).ok_or_else(|| format!("no quoted code in `{line}`"))?;
        // Markdown table formatting can widen the unquoted exemption dash to
        // the column width. Quoted condition names are literal.
        let unquoted_dash = !cell(2).is_empty() && cell(2).bytes().all(|byte| byte == b'-');
        let condition = match backticked(cell(2)) {
            Some(name) if typed && name == "-" => None,
            Some(name) => Some(name),
            None if unquoted_dash && typed => None,
            None if unquoted_dash => continue,
            None if typed => Some(cell(2)),
            None => return Err(format!("no quoted condition in `{line}`")),
        };
        rows.push(Row {
            code: code.to_owned(),
            condition: condition.map(str::to_owned),
            kind: typed.then(|| backticked(cell(3)).unwrap_or(cell(3)).to_owned()),
            reason: cell(4).to_owned(),
        });
    }
    Ok(rows)
}

/// Every condition the theme specifications list, with its source.
fn listed_conditions(root: &Path) -> Vec<(PathBuf, Row)> {
    let mut listed = Vec::new();
    let specs = root.join("project/specs");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&specs)
        .expect("reading project/specs")
        .map(|entry| entry.expect("reading a project/specs entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("SPC-1") && name.ends_with(".md"))
        })
        .collect();
    files.sort();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("reading a theme specification");
        listed.extend(
            parse_conditions(&text)
                .unwrap_or_else(|problem| panic!("{}: {problem}", path.display()))
                .into_iter()
                .map(|row| (path.clone(), row)),
        );
    }
    listed
}

fn owed_kinds(kind: DiagnosticKind) -> impl Iterator<Item = &'static str> {
    let extra: &[&str] = if kind.counterpart() != Counterpart::VlieOnly
        && kind.default_severity() == Severity::Error
    {
        &["recovery"]
    } else {
        &["configured", "suppressed"]
    };
    COMMON_KINDS.iter().chain(extra).copied()
}

fn check_kinds(
    code: &str,
    rows: &[&(PathBuf, Row)],
    descriptor: Option<DiagnosticKind>,
    problems: &mut Vec<String>,
) {
    let mut kinds = BTreeSet::new();
    for (_, row) in rows {
        let Some(kind) = row.kind.as_deref() else {
            continue;
        };
        if !COMMON_KINDS.contains(&kind) && !OTHER_KINDS.contains(&kind) {
            problems.push(format!("{code} has unknown condition kind {kind:?}"));
        }
        let reason = backticked(&row.reason).unwrap_or(&row.reason);
        if row.condition.is_none() && matches!(reason.trim(), "" | "-" | "—") {
            problems.push(format!("{code} {kind} has no reason for its exemption"));
        }
        kinds.insert(kind);
    }
    if let Some(descriptor) = descriptor
        && rows.iter().any(|(_, row)| row.kind.is_some())
    {
        for kind in owed_kinds(descriptor) {
            if !kinds.contains(kind) {
                problems.push(format!("{code} is missing condition kind {kind}"));
            }
        }
    }
}

/// The text inside a cell written as `` `text` ``.
fn backticked(cell: &str) -> Option<&str> {
    cell.strip_prefix('`')?.strip_suffix('`')
}

/// Every condition the diagnostics fixtures target, with the fixtures that
/// target each.
fn targeted_conditions(root: &Path) -> (BTreeMap<Condition, Vec<PathBuf>>, BTreeSet<Condition>) {
    let mut headers = BTreeSet::new();
    let mut targeted: BTreeMap<Condition, Vec<PathBuf>> = BTreeMap::new();
    for fixture in collect_fixtures(&root.join("tests/diagnostics")) {
        let source = vlie_gold::read_fixture(&fixture).expect("reading a fixture");
        let mut named: Vec<Condition> = Vec::new();
        let expectations = parse_annotations(&source)
            .unwrap_or_else(|error| panic!("{}: {error}", fixture.display()));
        named.extend(
            expectations
                .into_iter()
                .filter_map(|e| e.condition.map(|condition| (e.code, condition))),
        );
        let header = FixtureHeader::parse(&source)
            .unwrap_or_else(|error| panic!("{}: {error}", fixture.display()));
        headers.extend(header.tests.iter().cloned());
        named.extend(header.tests);
        let relative = fixture.strip_prefix(root).unwrap_or(&fixture).to_path_buf();
        for condition in named {
            targeted
                .entry(condition)
                .or_default()
                .push(relative.clone());
        }
    }
    (targeted, headers)
}

fn coverage_problems(
    listed: &[(PathBuf, Row)],
    targeted: &BTreeMap<Condition, Vec<PathBuf>>,
    headers: &BTreeSet<Condition>,
) -> Vec<String> {
    let descriptors: BTreeMap<&str, DiagnosticKind> = DiagnosticKind::ALL
        .iter()
        .map(|&kind| (kind.code(), kind))
        .collect();
    let mut by_code: BTreeMap<&str, Vec<&(PathBuf, Row)>> = BTreeMap::new();
    let mut conditions = BTreeSet::new();
    let mut problems = Vec::new();
    for entry @ (spec, row) in listed {
        let code = row.code.as_str();
        by_code.entry(code).or_default().push(entry);
        let spec = spec.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        if !descriptors.contains_key(code) {
            problems.push(format!("{spec} lists {code}, which no descriptor defines"));
        }
        if let Some(condition) = &row.condition {
            let key = (row.code.clone(), condition.clone());
            if !targeted.contains_key(&key) {
                problems.push(format!(
                    "{code} {condition} ({spec}) has no fixture that targets it"
                ));
            } else if matches!(
                row.kind.as_deref(),
                Some("near-miss" | "unknown" | "configured")
            ) && !headers.contains(&key)
            {
                problems.push(format!(
                    "{code} {condition} ({spec}) needs a //! tests: header"
                ));
            }
            conditions.insert(key);
        }
    }
    for (code, rows) in &by_code {
        check_kinds(code, rows, descriptors.get(code).copied(), &mut problems);
    }
    for ((code, condition), fixtures) in targeted {
        if by_code.contains_key(code.as_str())
            && !conditions.contains(&(code.clone(), condition.clone()))
        {
            for fixture in fixtures {
                problems.push(format!(
                    "{} names {code} {condition}, which its theme specification doesn't list",
                    fixture.display()
                ));
            }
        }
    }
    problems
}

#[test]
fn every_listed_condition_has_a_fixture() {
    let root = workspace_root();
    let listed = listed_conditions(root);
    assert!(
        !listed.is_empty(),
        "no theme specification lists a condition"
    );
    let (targeted, headers) = targeted_conditions(root);
    let problems = coverage_problems(&listed, &targeted, &headers);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn typed_conditions_require_owed_kinds_and_reasons() {
    let text = "### Conditions
| Code | Condition | Kind | What the fixture shows |
| `J00001` | `trigger` | fires | an illegal character |
| `J00001` | `named-condition` | fires | another illegal character |
| `J00001` | --- | unknown | |
| `J00001` | `---` | gate | a quoted condition name |
| `J00001` | - | typo | a reason |
| `J00031` | - | fires | a reason |
| `K46001` | - | fires | a reason |
| `K01066` | - | fires | a reason |
| `K00001` | - | fires | a reason |
| `K00001` | - | unknown | - |
| `K01066` | `-` | binary | — |
";
    let listed: Vec<_> = parse_conditions(text)
        .expect("well-formed tables")
        .into_iter()
        .map(|row| (PathBuf::from("theme.md"), row))
        .collect();
    let targeted = BTreeMap::from([(("J00001".to_owned(), "trigger".to_owned()), vec![])]);
    let problems = coverage_problems(&listed, &targeted, &BTreeSet::new());
    for expected in [
        "J00001 is missing condition kind near-miss",
        "J00001 is missing condition kind recovery",
        "J00001 unknown has no reason for its exemption",
        "J00001 named-condition (theme.md) has no fixture that targets it",
        "J00001 --- (theme.md) has no fixture that targets it",
        "J00001 has unknown condition kind \"typo\"",
        "J00031 is missing condition kind configured",
        "J00031 is missing condition kind suppressed",
        "K46001 is missing condition kind configured",
        "K46001 is missing condition kind suppressed",
        "K01066 is missing condition kind configured",
        "K01066 is missing condition kind suppressed",
        "K00001 is missing condition kind recovery",
        "K00001 unknown has no reason for its exemption",
        "K01066 binary has no reason for its exemption",
    ] {
        assert!(
            problems.iter().any(|p| p == expected),
            "{expected}: {problems:?}"
        );
    }
    for unexpected in [
        "J00031 is missing condition kind recovery",
        "K46001 is missing condition kind recovery",
        "K01066 is missing condition kind recovery",
        "K00001 is missing condition kind configured",
        "K00001 is missing condition kind suppressed",
        "J00001 is missing condition kind configured",
        "J00001 is missing condition kind suppressed",
    ] {
        assert!(
            !problems.iter().any(|p| p == unexpected),
            "{unexpected}: {problems:?}"
        );
    }
}

#[test]
fn header_conditions_require_header_targets_and_legacy_tables_remain_valid() {
    let text = "### Conditions
| Code | Condition | Kind | What the fixture shows |
| `J00031` | `silent` | near-miss | valid input |
| `J00031` | `unresolved` | unknown | unresolved input |
| `J00031` | `off` | configured | lint off |
### Other
### Conditions
| Code | Condition | What the fixture shows |
| `J00001` | `legacy` | an illegal character |
";
    let listed: Vec<_> = parse_conditions(text)
        .expect("well-formed tables")
        .into_iter()
        .map(|row| (PathBuf::from("theme.md"), row))
        .collect();
    let targeted = BTreeMap::from([
        (("J00031".to_owned(), "silent".to_owned()), vec![]),
        (("J00031".to_owned(), "unresolved".to_owned()), vec![]),
        (("J00031".to_owned(), "off".to_owned()), vec![]),
        (("J00001".to_owned(), "legacy".to_owned()), vec![]),
    ]);
    let problems = coverage_problems(&listed, &targeted, &BTreeSet::new());
    for name in ["silent", "unresolved", "off"] {
        assert!(problems.contains(&format!(
            "J00031 {name} (theme.md) needs a //! tests: header"
        )));
    }
    assert!(!problems.iter().any(|p| p.contains("J00001")));
    let headers = targeted.keys().cloned().collect();
    let problems = coverage_problems(&listed, &targeted, &headers);
    assert!(
        !problems
            .iter()
            .any(|p| p.contains("needs a //! tests: header"))
    );
}

#[test]
fn complete_typed_list_accepts_named_and_exempt_conditions() {
    let text = "### Conditions
| Code | Condition | Kind | What the fixture shows |
| `J00001` | `trigger` | `fires` | an illegal character |
| `J00001` | `valid` | `near-miss` | a legal character |
| `J00001` | `-` | `unknown` | no symbol lookup |
| `J00001` | ----- | `gate` | no language feature |
| `J00001` | - | `binary` | source text only |
| `J00001` | `continues` | `recovery` | subsequent code is analyzed |
";
    let listed: Vec<_> = parse_conditions(text)
        .expect("well-formed tables")
        .into_iter()
        .map(|row| (PathBuf::from("theme.md"), row))
        .collect();
    let targeted = BTreeMap::from([
        (("J00001".to_owned(), "trigger".to_owned()), vec![]),
        (("J00001".to_owned(), "valid".to_owned()), vec![]),
        (("J00001".to_owned(), "continues".to_owned()), vec![]),
    ]);
    let headers = BTreeSet::from([("J00001".to_owned(), "valid".to_owned())]);
    let problems = coverage_problems(&listed, &targeted, &headers);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_row_without_a_quoted_code_or_condition_is_reported() {
    let table = |row: &str| {
        format!(
            "### Conditions\n| Code | Condition | What the fixture shows |\n|:--|:--|:--|\n{row}\n"
        )
    };
    for row in [
        "| J00001 | `trigger` | an unquoted code |",
        "| `J00001` | trigger | an unquoted condition |",
        "| `J00001` | | no condition |",
    ] {
        let problem = parse_conditions(&table(row)).err();
        assert!(
            problem.as_ref().is_some_and(|p| p.contains(row)),
            "{row}: {problem:?}"
        );
    }
    // A dash records an inapplicable kind, and a table with other columns
    // under the heading lists no condition.
    let listed = parse_conditions(
        "### Conditions\n| Code | Condition | What the fixture shows |\n\
         | `J00001` | `trigger` | fires |\n| `J00001` | - | unknown: no name is read |\n\n\
         | Condition | Codes | Verdict |\n| Suppressed | `J00001` | not applicable |\n",
    )
    .expect("well-formed tables");
    let conditions: Vec<_> = listed.iter().map(|row| row.condition.as_deref()).collect();
    assert_eq!(conditions, [Some("trigger")]);
}

#[test]
fn unknown_codes_and_unlisted_fixture_conditions_are_rejected() {
    let text = "### Conditions
| Code | Condition | What the fixture shows |
| `J00001` | `trigger` | an illegal character |
| `J99999` | `ghost` | unknown descriptor code |
";
    let listed: Vec<_> = parse_conditions(text)
        .expect("well-formed table")
        .into_iter()
        .map(|row| (PathBuf::from("theme.md"), row))
        .collect();
    let targeted = BTreeMap::from([
        (
            ("J00001".to_owned(), "trigger".to_owned()),
            vec![PathBuf::from("a.java")],
        ),
        (
            ("J00001".to_owned(), "unlisted".to_owned()),
            vec![PathBuf::from("b.java")],
        ),
        (
            ("J99999".to_owned(), "ghost".to_owned()),
            vec![PathBuf::from("c.java")],
        ),
    ]);
    let problems = coverage_problems(&listed, &targeted, &BTreeSet::new());
    assert!(
        problems
            .iter()
            .any(|p| p == "theme.md lists J99999, which no descriptor defines"),
        "{problems:?}"
    );
    assert!(
        problems.iter().any(
            |p| p == "b.java names J00001 unlisted, which its theme specification doesn't list"
        ),
        "{problems:?}"
    );
}
