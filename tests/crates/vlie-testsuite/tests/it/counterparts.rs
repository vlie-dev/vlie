// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The counterpart test: each Java code's descriptor names the javac key javac
//! 25 reports for the code's rule (REQ-9783, ADR-0393).
//!
//! The evidence is the fixtures: on each line where an annotation targets a
//! code by naming a condition of its rule, the fixture's recorded verdict
//! (ADR-0401) holds the keys javac reports there. The test fails, naming the
//! code, the keys javac reported and the fixtures, when a code's counterpart
//! includes none of the keys javac reports on one of its targeted lines. A
//! targeted line where javac reports nothing is a disagreement the verdict
//! check owns, not a counterpart question, so it is left out here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use vlie_diagnostics::{CompilerKeyMap, Counterpart, DiagnosticKind};
use vlie_fixtures::{Verdict, javac_column_offset};
use vlie_gold::FixtureHeader;
use vlie_gold::annotations::{Expectation, parse_annotations, split_edits};
use vlie_gold::layer::{collect_fixtures, sidecar, workspace_root};

use crate::markdown::{java_codes, unwrapped};

/// What the fixtures show for one code.
#[derive(Default)]
struct Evidence {
    /// Each javac key seen on a targeted line, with how many lines showed it.
    keys: BTreeMap<String, usize>,
    /// Each targeted line's keys, with its fixture.
    lines: Vec<(PathBuf, usize, BTreeSet<String>)>,
}

/// A Java diagnostics fixture with a recorded verdict, before its stated edits,
/// which the verdict doesn't cover.
struct JudgedFixture {
    /// The path from the workspace root.
    path: PathBuf,
    source: String,
    header: FixtureHeader,
    verdict: Verdict,
    expectations: Vec<Expectation>,
    rows: Vec<GoldRow>,
}

/// Every fixture of `tests/diagnostics/java` that records a verdict.
///
/// # Panics
///
/// Panics on a fixture or a gold that can't be read or parsed, and when no
/// fixture records a verdict, because a check would then pass on evidence it
/// never saw.
fn judged_fixtures() -> Vec<JudgedFixture> {
    let root = workspace_root();
    let judged: Vec<_> = collect_fixtures(&root.join("tests/diagnostics/java"))
        .into_iter()
        .filter_map(|fixture| {
            let path = fixture.strip_prefix(root).unwrap_or(&fixture).to_path_buf();
            let text = of(&path, vlie_gold::read_fixture(&fixture));
            let (source, _) = of(&path, split_edits(&text));
            let mut header = of(&path, FixtureHeader::parse(source));
            let verdict = header.verdict.take()?;
            let expectations = of(&path, parse_annotations(source));
            let gold = of(&path, std::fs::read_to_string(sidecar(&fixture, ".gold")));
            Some(JudgedFixture {
                source: source.to_owned(),
                header,
                verdict,
                expectations,
                rows: gold_rows(&gold),
                path,
            })
        })
        .collect();
    assert!(!judged.is_empty(), "no Java fixture records a verdict");
    judged
}

/// The value of `result`, or a panic with its error and the path it is about.
fn of<T>(path: &Path, result: Result<T, impl std::fmt::Display>) -> T {
    result.unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The keys a counterpart names. A key narrowed by its fragment,
/// `key(fragment)`, or by a symbol kind, `key[kind]`, still names `key`
/// (ADR-0395).
fn named_keys(counterpart: Counterpart) -> BTreeSet<&'static str> {
    let Counterpart::Javac(keys) = counterpart else {
        return BTreeSet::new();
    };
    keys.iter()
        .map(|key| key.split(['(', '[']).next().unwrap_or(key))
        .collect()
}

fn bare(key: &str) -> &str {
    key.strip_prefix("compiler.err.")
        .or_else(|| key.strip_prefix("compiler.warn."))
        .unwrap_or(key)
}

fn unmatched_javac_key_problems(fixtures: &[JudgedFixture]) -> (usize, Vec<String>) {
    let mut evidence: BTreeMap<String, Evidence> = BTreeMap::new();
    for JudgedFixture {
        path,
        header,
        verdict,
        expectations,
        rows,
        ..
    } in fixtures
    {
        // A position no line can carry is stated with `at:`, and its target
        // is the code a `tests:` line names, because `at:` takes no condition.
        let tested: BTreeSet<&str> = header.tests.iter().map(|(c, _)| c.as_str()).collect();
        let targeted = expectations.iter().filter(|e| e.condition.is_some()).chain(
            header
                .at
                .iter()
                .filter(|e| tested.contains(e.code.as_str())),
        );
        for expectation in targeted {
            let code = expectation.code.clone();
            let line = reported_line(expectation, rows);
            let keys: BTreeSet<String> = verdict
                .diagnostics
                .iter()
                .filter(|d| d.line == line)
                .map(|d| bare(&d.key).to_string())
                .collect();
            if keys.is_empty() {
                continue;
            }
            let entry = evidence.entry(code).or_default();
            for key in &keys {
                *entry.keys.entry(key.clone()).or_default() += 1;
            }
            entry.lines.push((path.clone(), line, keys));
        }
    }

    let mut problems = Vec::new();
    for kind in DiagnosticKind::ALL {
        let Some(found) = evidence.get(kind.code()) else {
            continue;
        };
        let named = named_keys(kind.counterpart());
        let missed: Vec<String> = found
            .lines
            .iter()
            .filter(|(_, _, keys)| !keys.iter().any(|k| named.contains(k.as_str())))
            .map(|(path, line, keys)| {
                let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
                format!("{}:{line} [{}]", path.display(), keys.join(", "))
            })
            .collect();
        if !missed.is_empty() {
            let seen: Vec<String> = found
                .keys
                .iter()
                .map(|(k, n)| format!("{k} ({n})"))
                .collect();
            problems.push(format!(
                "{} names {:?}; javac reports {}; lines its counterpart misses:\n    {}",
                kind.code(),
                kind.counterpart(),
                seen.join(", "),
                missed.join("\n    ")
            ));
        }
    }
    (evidence.len(), problems)
}

#[test]
fn every_java_code_names_the_key_javac_reports() {
    let (evidenced, problems) = unmatched_javac_key_problems(&judged_fixtures());
    assert!(evidenced > 0, "no annotation targets a condition");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn wrong_line_problems(fixtures: &[JudgedFixture]) -> (usize, Vec<String>) {
    let mut problems = Vec::new();
    let mut compared = 0;
    for JudgedFixture {
        path,
        verdict,
        expectations,
        rows,
        ..
    } in fixtures
    {
        for expectation in expectations.iter().filter(|e| e.condition.is_some()) {
            let kind = DiagnosticKind::from_code(&expectation.code);
            let named = kind.map_or_else(BTreeSet::new, |kind| named_keys(kind.counterpart()));
            if named.is_empty() {
                continue;
            }
            compared += 1;
            let line = reported_line(expectation, rows);
            let on_line = verdict.diagnostics.iter().any(|d| d.line == line);
            let elsewhere: Vec<usize> = verdict
                .diagnostics
                .iter()
                .filter(|d| d.line != line && named.contains(bare(&d.key)))
                .map(|d| d.line)
                .collect();
            if !on_line && !elsewhere.is_empty() {
                problems.push(format!(
                    "{}:{} {} where javac reports it on line {:?}",
                    path.display(),
                    line,
                    expectation.code,
                    elsewhere
                ));
            }
        }
    }
    (compared, problems)
}

/// Each Java code reports on the line javac reports its key on (REQ-9783).
///
/// On a targeted line of a code whose descriptor names javac keys, javac
/// reports nothing, while the fixture's verdict shows one of those keys on
/// another line: Vlie found javac's problem and put it on the wrong line, as
/// a method's name for javac's `@Override`.
#[test]
fn every_java_code_reports_on_the_line_javac_reports() {
    let (compared, problems) = wrong_line_problems(&judged_fixtures());
    assert!(
        compared > 0,
        "no annotation targets a code javac has a key for"
    );
    assert!(
        problems.is_empty(),
        "{} targeted line(s) differ from javac's:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// One diagnostic row of a gold file: its code, its range as one-based
/// `(line, column)` pairs with an exclusive end, and the position it records
/// as javac's, when it records one apart from its start.
struct GoldRow {
    code: String,
    start: (usize, usize),
    end: (usize, usize),
    reported: Option<(usize, usize)>,
}

impl GoldRow {
    /// Whether javac's `position` is the row's: inside its range, at the
    /// start of an empty one, or the one it records.
    fn holds(&self, position: (usize, usize)) -> bool {
        (self.start <= position && position < self.end)
            || (self.start == self.end && position == self.start)
            || self.reported == Some(position)
    }
}

/// The position javac reports may differ from the start of the displayed
/// diagnostic that a fixture's annotation marks. Only a gold row matching
/// the annotation's own code and start can supply that reported position.
fn reported_line(expectation: &Expectation, rows: &[GoldRow]) -> usize {
    let mut matching = rows.iter().filter(|row| {
        row.code == expectation.code
            && row.start.0 == expectation.line
            && expectation
                .column
                .is_none_or(|column| row.start.1 == column)
    });
    let Some(row) = matching.next() else {
        return expectation.line;
    };
    let line = row.reported.map_or(expectation.line, |position| position.0);
    // Line-only annotations may match several diagnostics. Use an alternate
    // line only when every compatible row agrees on it.
    if matching.all(|row| row.reported.map_or(expectation.line, |position| position.0) == line) {
        line
    } else {
        expectation.line
    }
}

fn line_col(text: &str) -> Option<(usize, usize)> {
    let (line, column) = text.split_once(':')?;
    Some((line.parse().ok()?, column.parse().ok()?))
}

/// The rows of a gold file's `## Diagnostics` block, with the `reported`
/// line that follows a row which records javac's position.
///
/// # Panics
///
/// Panics when the block or a row's range is missing.
fn gold_rows(gold: &str) -> Vec<GoldRow> {
    let (_, block) = gold
        .split_once("## Diagnostics\n")
        .expect("a diagnostics gold has a `## Diagnostics` block");
    let mut rows: Vec<GoldRow> = Vec::new();
    for line in block.lines() {
        if line.starts_with("## ") {
            break;
        }
        let trimmed = line.trim_start();
        if let Some(position) = trimmed.strip_prefix("reported") {
            if let (Some(row), Some(at)) = (rows.last_mut(), line_col(position.trim())) {
                row.reported = Some(at);
            }
            continue;
        }
        let Some(code) = line
            .split_whitespace()
            .next()
            .filter(|w| w.len() == 6 && w.starts_with('J'))
        else {
            continue;
        };
        // The message and the text after the range may both hold quotation
        // marks, so only its form tells the range.
        let (start, end) = line
            .split_whitespace()
            .find_map(|word| {
                let (start, end) = word.split_once("..")?;
                Some((line_col(start)?, line_col(end)?))
            })
            .unwrap_or_else(|| panic!("no range in the gold row {line:?}"));
        rows.push(GoldRow {
            code: code.to_string(),
            start,
            end,
            reported: None,
        });
    }
    rows
}

/// Converts a javac position to the gold harness's one-based scalar column.
fn gold_column(line: &str, column: usize) -> usize {
    line[..javac_column_offset(line, column)].chars().count() + 1
}

#[test]
fn supplementary_characters_use_scalar_gold_columns() {
    assert_eq!(gold_column("/*😀*/\tint y;", 13), 11);
    assert_eq!(gold_column("f(\"😀😀\", y", 11), 9);
    assert_eq!(gold_column("\tf(\"😀😀\", y", 19), 10);
}

/// Each Java diagnostic's range contains the position javac reports its key
/// at, or records that position (REQ-5353, ADR-0531).
#[test]
fn every_java_range_contains_the_position_javac_reports() {
    let keys = CompilerKeyMap::from_descriptors();
    let mut problems = Vec::new();
    for fixture in &judged_fixtures() {
        problems.extend(
            misplaced_ranges(fixture, &keys)
                .into_iter()
                .map(|problem| format!("{} {problem}", fixture.path.display())),
        );
    }
    assert!(
        problems.is_empty(),
        "{} range(s) miss javac's position:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// The gold rows of `fixture` that miss the position its verdict records for
/// their key.
///
/// For each gold row whose code names javac keys, the verdict's positions of
/// those keys on the row's lines are its candidates; the row passes when its
/// range holds one of them, its empty range starts at one, or its recorded
/// position is one. A row with no candidate on its lines is left to the line
/// test above.
///
/// A `no-jdk` fixture hides the JDK from Vlie and not from javac, so a name
/// that Vlie can't resolve for that reason has no position of its own. There,
/// a position another row holds is that row's and no candidate for the name.
fn misplaced_ranges(fixture: &JudgedFixture, keys: &CompilerKeyMap) -> Vec<String> {
    let JudgedFixture {
        source,
        header,
        verdict,
        rows,
        ..
    } = fixture;
    let hides_the_jdk = header.workspace_classpath.as_deref() == Some("no-jdk");
    let lines: Vec<&str> = source.lines().collect();
    // The verdict's positions of the row's keys, on any line.
    let positions = |kind: DiagnosticKind| -> Vec<(usize, usize)> {
        if !matches!(kind.counterpart(), Counterpart::Javac(_)) {
            return Vec::new();
        }
        verdict
            .diagnostics
            .iter()
            // An error without a position has no line.
            .filter(|d| {
                d.line > 0
                    && keys
                        .codes_narrowed(&d.key, d.fragment.as_deref(), d.kind.as_deref())
                        .is_some_and(|codes| codes.iter().any(|code| code == kind.code()))
            })
            .map(|d| {
                let text = lines.get(d.line - 1).copied().unwrap_or("");
                (d.line, gold_column(text, d.column))
            })
            .collect()
    };
    let mut problems = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let Some(kind) = DiagnosticKind::from_code(&row.code) else {
            continue;
        };
        let held_by_another = |position: &(usize, usize)| {
            rows.iter().enumerate().any(|(other, held)| {
                other != index
                    && held.holds(*position)
                    && DiagnosticKind::from_code(&held.code)
                        .is_some_and(|kind| positions(kind).contains(position))
            })
        };
        let candidates: Vec<(usize, usize)> = positions(kind)
            .into_iter()
            .filter(|(line, _)| {
                (row.start.0..=row.end.0).contains(line)
                    || row.reported.is_some_and(|at| at.0 == *line)
            })
            .filter(|position| {
                !(hides_the_jdk && kind.is_unresolved_name() && held_by_another(position))
            })
            .collect();
        if !candidates.is_empty() && !candidates.iter().any(|position| row.holds(*position)) {
            problems.push(format!(
                "{} {}:{}..{}:{} misses javac's {:?}",
                row.code, row.start.0, row.start.1, row.end.0, row.end.1, candidates
            ));
        }
    }
    problems
}

/// A name the hidden JDK leaves unresolved isn't measured by the position of
/// another report, and every other range still is.
#[test]
fn a_hidden_jdk_leaves_a_name_without_a_javac_position() {
    let verdict = "//! verdict: javac 27.0.1.1 reject h=4d6999db11d11cdc \
                   compiler.err.cant.resolve.location@3:20\n";
    let class = "class C { String v = missing; }\n";
    let hidden = format!("//! workspace-classpath: no-jdk\n{verdict}{class}");
    let visible = format!("//! tests: J06004 name\n{verdict}{class}");
    let gold = |name: &str| {
        format!(
            "## Diagnostics\n  (count: 2)\n\
             J06007    UnresolvedTypeRef    Cannot resolve type.  3:11..3:17    \"String\"\n\
             J06004    UnresolvedName       Cannot find symbol.   {name}    \"missing\"\n"
        )
    };
    let keys = CompilerKeyMap::from_descriptors();
    let misplaced_ranges = |source: &str, gold: &str, keys: &CompilerKeyMap| {
        let mut header = FixtureHeader::parse(source).expect("a valid header");
        let fixture = JudgedFixture {
            path: PathBuf::from("C.java"),
            source: source.to_owned(),
            verdict: header.verdict.take().expect("a verdict"),
            header,
            expectations: Vec::new(),
            rows: gold_rows(gold),
        };
        misplaced_ranges(&fixture, keys)
    };
    let right = gold("3:20..3:27");
    assert_eq!(
        misplaced_ranges(&hidden, &right, &keys),
        Vec::<String>::new()
    );
    assert_eq!(
        misplaced_ranges(&visible, &right, &keys),
        ["J06007 3:11..3:17 misses javac's [(3, 20)]"]
    );
    let narrowed = visible.replace(
        "compiler.err.cant.resolve.location@",
        "compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@",
    );
    assert!(misplaced_ranges(&narrowed, &right, &keys).is_empty());
    let wrong = gold("3:18..3:19");
    assert_eq!(misplaced_ranges(&hidden, &wrong, &keys).len(), 2);
}

/// A message that quotes the `"""` of a text block doesn't end the part of
/// the row that holds its range.
#[test]
fn a_row_keeps_the_range_after_a_message_with_quotation_marks() {
    let gold = "## Diagnostics\n  (count: 2)\n\
                J00019    JIllegalTextBlockOpen     A text-block opener \"\"\" must be followed \
                by a line break (JLS §3.10.6).  2:22..2:28    \"\"\"\"   \"\n\
                J00018    JUnterminatedTextBlock    Add \"\"\" on its own line.  5:16..6:1     \
                \"\"\"\"\\n\"\n";
    let rows: Vec<_> = gold_rows(gold)
        .into_iter()
        .map(|row| (row.code, row.start, row.end))
        .collect();
    assert_eq!(
        rows,
        [
            ("J00019".to_owned(), (2, 22), (2, 28)),
            ("J00018".to_owned(), (5, 16), (6, 1)),
        ]
    );
}

/// The codes `text` introduces by name (`J33005 ObsoleteSourceLevel`) or in a
/// parenthesized label (`(`J33048`)`), each once and in order. A bare code
/// elsewhere is a cross-reference.
fn introduced_codes(text: &str) -> Vec<String> {
    let mut codes: Vec<String> = Vec::new();
    for (at, code) in java_codes(text) {
        let after = &text[at + 6..];
        let named = after
            .strip_prefix(' ')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()));
        let label = text[..at].ends_with("(`") && after.starts_with("`)");
        if (named || label) && !codes.iter().any(|known| known == code) {
            codes.push(code.to_owned());
        }
    }
    codes
}

/// Each backticked javac key (`compiler.err.*`, `compiler.warn.*`) in `text`.
fn javac_keys(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .filter(|w| w.starts_with("compiler.err.") || w.starts_with("compiler.warn."))
        .map(|w| bare(w).to_string())
        .collect()
}

/// Whether the specification file `name` is a Java theme specification: its
/// slug names the `java` language, as in `SPC-1828-java-...`.
fn is_java_specification(name: &str) -> bool {
    name.strip_prefix("SPC-")
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(number, slug)| {
            number.bytes().all(|b| b.is_ascii_digit())
                && slug.starts_with("java-")
                && name.ends_with(".md")
        })
}

/// The javac keys `line` gives to each code. A bullet that introduces codes
/// before `javac ref:` gives its keys to those codes, pairing them in order
/// when there are as many keys as codes; any other line gives its keys to the
/// code of the enclosing `###` heading.
fn line_refs(line: &str, heading_code: Option<&str>) -> Vec<(String, Vec<String>)> {
    let Some(at) = line.find("javac ref") else {
        return Vec::new();
    };
    let mut codes = if line.starts_with("- ") {
        introduced_codes(&line[..at])
    } else {
        Vec::new()
    };
    if codes.is_empty() {
        codes.extend(heading_code.map(str::to_string));
    }
    let keys = javac_keys(&line[at..]);
    if codes.len() > 1 && codes.len() == keys.len() {
        codes
            .into_iter()
            .zip(keys)
            .map(|(code, key)| (code, vec![key]))
            .collect()
    } else {
        codes.into_iter().map(|code| (code, keys.clone())).collect()
    }
}

fn parse_specification_refs(
    name: &str,
    text: &str,
    refs: &mut BTreeMap<String, (BTreeSet<String>, String)>,
) {
    let text = unwrapped(text);
    let mut heading_code: Option<String> = None;
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("### ") {
            heading_code = heading
                .split_whitespace()
                .next()
                .filter(|w| w.len() == 6 && java_codes(w).next().is_some())
                .map(str::to_string);
            continue;
        }
        if line.starts_with("## ") {
            heading_code = None;
            continue;
        }
        for (code, keys) in line_refs(line, heading_code.as_deref()) {
            let entry = refs
                .entry(code)
                .or_insert_with(|| (BTreeSet::new(), name.to_owned()));
            entry.0.extend(keys);
        }
    }
}

/// Each `javac ref:` key a Java theme specification gives for a code, with
/// the specification it came from. A code owns the refs of its `###` section,
/// and of a bullet that introduces it before `javac ref:`.
///
/// # Panics
///
/// Panics when a specification can't be read or none gives a key.
fn specification_refs(root: &Path) -> BTreeMap<String, (BTreeSet<String>, String)> {
    let mut refs: BTreeMap<String, (BTreeSet<String>, String)> = BTreeMap::new();
    for entry in std::fs::read_dir(root.join("project/specs")).expect("reading project/specs") {
        let path = entry.expect("reading a project/specs entry").path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if !is_java_specification(&name) {
            continue;
        }
        let text = of(&path, std::fs::read_to_string(&path));
        parse_specification_refs(&name, &text, &mut refs);
    }
    assert!(!refs.is_empty(), "no Java specification gives a javac key");
    refs
}

fn spec_counterpart_mismatch_problems(
    refs: &BTreeMap<String, (BTreeSet<String>, String)>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for kind in DiagnosticKind::ALL {
        let Some((keys, spec)) = refs.get(kind.code()) else {
            continue;
        };
        let Counterpart::Javac(named) = kind.counterpart() else {
            continue;
        };
        let stray: Vec<&String> = keys
            .iter()
            .filter(|k| {
                !named
                    .iter()
                    .any(|n| n.split(['(', '[']).next().unwrap_or(n) == k.as_str() || n == k)
            })
            .collect();
        if !stray.is_empty() {
            problems.push(format!(
                "{spec}: {} names javac ref {stray:?}, and its descriptor names {named:?}",
                kind.code()
            ));
        }
    }
    problems
}

#[test]
fn every_java_specification_names_the_descriptor_counterpart() {
    let refs = specification_refs(workspace_root());
    let problems = spec_counterpart_mismatch_problems(&refs);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn synthetic_judged_fixture(source: &str, gold: &str) -> JudgedFixture {
    let mut header = FixtureHeader::parse(source).expect("valid synthetic header");
    let verdict = header.verdict.take().expect("synthetic verdict");
    let expectations = parse_annotations(source).expect("valid synthetic annotations");
    JudgedFixture {
        path: PathBuf::from("Synthetic.java"),
        source: source.to_owned(),
        header,
        verdict,
        expectations,
        rows: gold_rows(gold),
    }
}

#[test]
fn counterpart_checks_reject_mismatched_keys_wrong_lines_and_mismatched_spec_refs() {
    let matching_source = "\
//! verdict: javac 27.0.1.1 reject h=4d6999db11d11cdc compiler.err.cant.resolve.location@2:19
class C { int x = missing; } //~ J06004 missing-name
";
    let matching_gold = "\
## Diagnostics
  (count: 1)
J06004    UnresolvedName    Cannot find symbol.  2:19..2:26    \"missing\"
";
    let matching = synthetic_judged_fixture(matching_source, matching_gold);
    let keys = CompilerKeyMap::from_descriptors();
    assert_eq!(
        unmatched_javac_key_problems(std::slice::from_ref(&matching)),
        (1, Vec::new())
    );
    assert_eq!(
        wrong_line_problems(std::slice::from_ref(&matching)),
        (1, Vec::new())
    );
    assert!(misplaced_ranges(&matching, &keys).is_empty());

    // Mismatched javac key on the targeted line is rejected.
    let wrong_key_source = "\
//! verdict: javac 27.0.1.1 reject h=4d6999db11d11cdc compiler.err.cant.access@2:19
class C { int x = missing; } //~ J06004 missing-name
";
    let wrong_key = synthetic_judged_fixture(wrong_key_source, matching_gold);
    let (evidenced, key_problems) = unmatched_javac_key_problems(&[wrong_key]);
    assert_eq!(evidenced, 1);
    assert_eq!(key_problems.len(), 1, "{key_problems:?}");
    assert!(
        key_problems[0].contains("J06004") && key_problems[0].contains("cant.access"),
        "{key_problems:?}"
    );

    // Wrong line: Vlie targets line 2 while javac reports the counterpart on line 3.
    let wrong_line_source = "\
//! verdict: javac 27.0.1.1 reject h=4d6999db11d11cdc compiler.err.cant.resolve.location@3:13
class C { //~ J06004 missing-name
    int x = missing;
}
";
    let wrong_line_gold = "\
## Diagnostics
  (count: 1)
J06004    UnresolvedName    Cannot find symbol.  2:1..2:6    \"class\"
";
    let wrong_line = synthetic_judged_fixture(wrong_line_source, wrong_line_gold);
    let (compared, line_problems) = wrong_line_problems(&[wrong_line]);
    assert_eq!(compared, 1);
    assert_eq!(line_problems.len(), 1, "{line_problems:?}");
    assert!(
        line_problems[0].contains("Synthetic.java:2 J06004") && line_problems[0].contains("[3]"),
        "{line_problems:?}"
    );

    // Out-of-range position: javac column lies outside the reported gold range.
    let out_of_range_gold = "\
## Diagnostics
  (count: 1)
J06004    UnresolvedName    Cannot find symbol.  2:1..2:6    \"class\"
";
    let out_of_range = synthetic_judged_fixture(matching_source, out_of_range_gold);
    let range_problems = misplaced_ranges(&out_of_range, &keys);
    assert_eq!(range_problems.len(), 1, "{range_problems:?}");
    assert!(range_problems[0].contains("J06004 2:1..2:6 misses javac's [(2, 19)]"));

    // Mismatched javac ref in a Java theme specification vs descriptor counterpart.
    let mut good_refs = BTreeMap::new();
    parse_specification_refs(
        "SPC-1999-java-synthetic.md",
        "### J06004 UnresolvedName\njavac ref: `compiler.err.cant.resolve.location`.\n",
        &mut good_refs,
    );
    assert!(spec_counterpart_mismatch_problems(&good_refs).is_empty());

    let mut bad_refs = BTreeMap::new();
    parse_specification_refs(
        "SPC-1999-java-synthetic.md",
        "### J06004 UnresolvedName\njavac ref: `compiler.err.unrelated.key`.\n",
        &mut bad_refs,
    );
    let spec_problems = spec_counterpart_mismatch_problems(&bad_refs);
    assert_eq!(spec_problems.len(), 1, "{spec_problems:?}");
    assert!(
        spec_problems[0].contains("SPC-1999-java-synthetic.md")
            && spec_problems[0].contains("J06004")
            && spec_problems[0].contains("unrelated.key"),
        "{spec_problems:?}"
    );
}

#[test]
fn java_specification_selection_reads_every_java_theme_and_bullet_refs() {
    assert!(is_java_specification(
        "SPC-1020-java-lexical-diagnostics.md"
    ));
    assert!(is_java_specification(
        "SPC-1828-java-documentation-comment-syntax-diagnostics.md"
    ));
    assert!(!is_java_specification(
        "SPC-1510-kotlin-lexical-diagnostics.md"
    ));
    assert!(!is_java_specification("SPC-0100-vlie-architecture.md"));

    let refs = specification_refs(workspace_root());
    assert!(
        refs.get("J04005")
            .is_some_and(|(keys, _)| keys.contains("cant.access")),
        "J04005 lacks the specification ref cant.access"
    );
    for (code, key) in [
        ("J33001", "unsupported.encoding"),
        ("J33005", "option.obsolete.source"),
        ("J33048", "big.major.version"),
        ("J33052", "preview.feature.use.classfile"),
        ("J33057", "unknown.enum.constant"),
    ] {
        let found = refs.get(code).is_some_and(|(keys, _)| keys.contains(key));
        assert!(found, "{code} lacks the specification ref {key}");
    }
}

#[test]
fn line_refs_credit_a_prose_line_to_the_heading_code_only() {
    let line = "Reports J06009 ClassFileUnreadable first. javac ref: `compiler.err.cant.access`.";
    assert_eq!(
        line_refs(line, Some("J04005")),
        vec![("J04005".to_string(), vec!["cant.access".to_string()])]
    );
    assert!(line_refs(line, None).is_empty());
}

#[test]
fn line_refs_pair_a_bullet_with_its_own_codes() {
    let one = "- **Level (`J33048`):** reports `J33048 Big` (`Warning`). javac ref: `compiler.warn.big.major.version`.";
    assert_eq!(
        line_refs(one, Some("J33000")),
        vec![("J33048".to_string(), vec!["big.major.version".to_string()])]
    );
    let many = "- Reports `J33051 A` and `J33052 B`. javac refs: `compiler.err.x.disabled`, `compiler.warn.x.use`.";
    assert_eq!(
        line_refs(many, None),
        vec![
            ("J33051".to_string(), vec!["x.disabled".to_string()]),
            ("J33052".to_string(), vec!["x.use".to_string()]),
        ]
    );
    let cross = "- **Ceiling (`J33048`):** unreadable at `J06009` otherwise. javac ref: `compiler.warn.big.major.version`.";
    assert_eq!(
        line_refs(cross, None),
        vec![("J33048".to_string(), vec!["big.major.version".to_string()])]
    );
}

#[test]
fn named_keys_strips_narrowing_and_rejects_unmatched_keys() {
    let keys = named_keys(Counterpart::Javac(&[
        "cant.resolve(symbol)",
        "cant.apply.symbol[method]",
    ]));
    assert!(keys.contains("cant.resolve"));
    assert!(keys.contains("cant.apply.symbol"));
    assert!(!keys.contains("unrelated.key"));
    assert!(named_keys(Counterpart::VlieOnly).is_empty());
    assert_eq!(bare("compiler.err.cant.resolve"), "cant.resolve");
    assert_eq!(bare("compiler.warn.raw.types"), "raw.types");
    assert_eq!(bare("plain.key"), "plain.key");
}
