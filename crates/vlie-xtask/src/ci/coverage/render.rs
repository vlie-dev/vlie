// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Writes the reports: `report.json`, the Markdown of the summary page, an
//! LCOV file for each report, and pages to browse.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use super::combine::{CrateReport, Merged, Report, UnitCrate};
use super::model::{Figures, Files};

/// The changed lines that hold code, and those that no unit test reaches.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Changed {
    pub(super) covered: u64,
    pub(super) total: u64,
    pub(super) unreached: BTreeMap<String, BTreeSet<u32>>,
}

/// The lines that `diff`, made without context, adds or changes, as far as
/// `unit` has them as code.
pub(super) fn changed_lines(diff: &str, unit: &Files) -> Changed {
    let mut changed = Changed::default();
    let mut file = None;
    for line in diff.lines() {
        if let Some(path) = line.strip_prefix("+++ ") {
            file = path.strip_prefix("b/").and_then(|path| {
                let coverage = unit.get(path)?;
                Some((path, coverage))
            });
        } else if let Some((path, coverage)) = file
            && let Some(hunk) = line.strip_prefix("@@ ")
            && let Some(added) = hunk.split(' ').find_map(|side| side.strip_prefix('+'))
        {
            let (start, count) = added.split_once(',').unwrap_or((added, "1"));
            let (Ok(start), Ok(count)) = (start.parse::<u32>(), count.parse::<u32>()) else {
                continue;
            };
            for line in start..start.saturating_add(count) {
                if !coverage.lines.all.contains(&line) {
                    continue;
                }
                changed.total += 1;
                if coverage.lines.hit.contains(&line) {
                    changed.covered += 1;
                } else {
                    let unreached = changed.unreached.entry(path.to_owned()).or_default();
                    unreached.insert(line);
                }
            }
        }
    }
    changed
}

/// `1-3, 7` for the lines 1, 2, 3, and 7.
fn ranges(lines: &BTreeSet<u32>) -> String {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for &line in lines {
        match ranges.last_mut() {
            Some((_, end)) if *end + 1 == line => *end = line,
            _ => ranges.push((line, line)),
        }
    }
    let ranges: Vec<_> = ranges
        .into_iter()
        .map(|(start, end)| {
            if start == end {
                start.to_string()
            } else {
                format!("{start}-{end}")
            }
        })
        .collect();
    ranges.join(", ")
}

/// What is covered less than in `before`.
fn lowered(report: &Report, before: &Report) -> Vec<String> {
    let mut lowered = Vec::new();
    let mut note = |what: String, now: Figures, then: Figures| {
        if now.is_lower_than(then) {
            lowered.push(what);
        }
    };
    // The total of a run that measured some crates compares with nothing.
    if report.mode == before.mode {
        note("unit tests, in total".to_owned(), report.unit.total, before.unit.total);
    }
    let crates = report.unit.crates.iter().chain(&report.unit.test_crates);
    for (name, now) in crates {
        let then = before.unit.crates.get(name);
        if let Some(then) = then.or_else(|| before.unit.test_crates.get(name)) {
            note(format!("unit tests of {name}"), now.report.total, then.report.total);
        }
    }
    if let (Some(now), Some(then)) = (&report.gold, &before.gold) {
        note("gold fixtures, in total".to_owned(), now.all.total, then.all.total);
        for (name, now) in &now.all.crates {
            if let Some(then) = then.all.crates.get(name) {
                note(format!("gold fixtures in {name}"), now.total, then.total);
            }
        }
    }
    lowered
}

fn row(out: &mut String, cells: &[String]) {
    // Writing to a string can't fail.
    let _ = writeln!(out, "| {} |", cells.join(" | "));
}

fn header(out: &mut String, cells: &[&str]) {
    let _ = writeln!(out, "\n| {} |", cells.join(" | "));
    let _ = writeln!(out, "|{}", " --- |".repeat(cells.len()));
}

fn figures(figures: Figures) -> [String; 3] {
    [
        figures.lines.show(),
        figures.regions.show(),
        figures.functions.show(),
    ]
}

fn unit_table(
    out: &mut String,
    crates: &BTreeMap<String, UnitCrate>,
    before: Option<&Report>,
    total: Option<(Figures, Option<Figures>)>,
) {
    let mut head = vec!["Crate", "Lines", "Regions", "Functions"];
    if before.is_some() {
        head.push("Lines before");
    }
    head.extend(["Tests", "Time"]);
    header(out, &head);
    for (name, krate) in crates {
        let mut cells = vec![name.clone()];
        cells.extend(figures(krate.report.total));
        if let Some(before) = before {
            let then = before.unit.crates.get(name);
            let then = then.or_else(|| before.unit.test_crates.get(name));
            cells.push(then.map_or_else(|| "–".to_owned(), |c| c.report.total.lines.show()));
        }
        cells.push(krate.tests.to_string());
        cells.push(format!("{:.1} s", krate.seconds));
        row(out, &cells);
    }
    if let Some((total, then)) = total {
        let mut cells = vec!["**Workspace**".to_owned()];
        cells.extend(figures(total));
        if before.is_some() {
            cells.push(then.map_or_else(|| "–".to_owned(), |then| then.lines.show()));
        }
        cells.extend([String::new(), String::new()]);
        row(out, &cells);
    }
}

fn division_table<'a>(
    out: &mut String,
    first: &str,
    rows: impl Iterator<Item = (&'a str, Figures)>,
) {
    header(out, &[first, "Lines", "Regions", "Functions"]);
    for (name, total) in rows {
        let mut cells = vec![name.to_owned()];
        cells.extend(figures(total));
        row(out, &cells);
    }
}

fn modules<'a>(
    out: &mut String,
    title: &str,
    crates: impl Iterator<Item = (&'a String, &'a CrateReport)>,
) {
    let _ = writeln!(out, "\n<details><summary>{title}</summary>");
    let modules = crates.flat_map(|(_, krate)| &krate.modules);
    division_table(out, "Module", modules.map(|(name, f)| (name.as_str(), *f)));
    let _ = writeln!(out, "\n</details>");
}

/// The Markdown without the tables of the modules, which the report of a CI
/// run takes over.
fn brief(report: &Report, before: Option<&Report>, changed: Option<&Changed>) -> String {
    let mut out = "## Test coverage\n".to_owned();
    if let Some(before) = before {
        let lowered = lowered(report, before);
        if !lowered.is_empty() {
            let _ = writeln!(
                out,
                "\n> [!WARNING]\n> Coverage is lower than on {}: {}.",
                before.commit,
                lowered.join("; ")
            );
        }
        let _ = writeln!(out, "\nCompared with commit {}.", before.commit);
    } else {
        let _ = writeln!(out, "\nThere is no earlier report to compare with.");
    }
    if let Some(changed) = changed {
        let lines = super::model::Count {
            covered: changed.covered,
            total: changed.total,
        };
        let _ = writeln!(
            out,
            "\n### Changed lines\n\nCovered by unit tests: {}.",
            lines.show()
        );
        if !changed.unreached.is_empty() {
            let _ = writeln!(out, "\nNo unit test reaches:\n");
            for (path, lines) in &changed.unreached {
                let _ = writeln!(out, "- `{path}`: {}", ranges(lines));
            }
        }
    }
    let _ = writeln!(out, "\n### Unit tests");
    if report.unit.crates.is_empty() && report.unit.test_crates.is_empty() {
        let _ = writeln!(out, "\nNo crate changed, so none was measured.");
    } else {
        let full = report.mode == super::plan::Mode::Full;
        let then = before.filter(|b| b.mode == report.mode).map(|b| b.unit.total);
        let total = full.then_some((report.unit.total, then));
        unit_table(&mut out, &report.unit.crates, before, total);
    }
    if !report.unit.test_crates.is_empty() {
        let _ = writeln!(out, "\n#### Tools for tests, not part of the product");
        unit_table(&mut out, &report.unit.test_crates, before, None);
    }
    let _ = writeln!(out, "\n### Gold fixtures");
    if let Some(gold) = &report.gold {
        let then = before.and_then(|before| before.gold.as_ref());
        let mut head = vec!["Crate", "Lines", "Regions", "Functions"];
        if then.is_some() {
            head.push("Lines before");
        }
        header(&mut out, &head);
        let workspace = (
            "**Workspace**",
            gold.all.total,
            then.map(|then| then.all.total),
        );
        let crates = gold.all.crates.iter().map(|(name, krate)| {
            let then = then.and_then(|then| then.all.crates.get(name));
            (name.as_str(), krate.total, then.map(|then| then.total))
        });
        for (name, now, before) in crates.chain([workspace]) {
            let mut cells = vec![name.to_owned()];
            cells.extend(figures(now));
            if then.is_some() {
                cells.push(before.map_or_else(|| "–".to_owned(), |f| f.lines.show()));
            }
            row(&mut out, &cells);
        }
        let kinds = gold.kinds.iter().chain(&gold.languages);
        division_table(
            &mut out,
            "Fixtures",
            kinds.map(|(name, slice)| (name.as_str(), slice.total)),
        );
    } else {
        let _ = writeln!(
            out,
            "\nNot measured: this run takes only some of the fixtures."
        );
    }
    let tests: usize = report.integration_tests.values().sum();
    let names: Vec<_> = report.integration_tests.keys().map(String::as_str).collect();
    let _ = writeln!(
        out,
        "\nIntegration tests, counted in neither report: {tests} test programs ({}).",
        names.join(", ")
    );
    out
}

/// The whole Markdown: [`brief`] and the tables by module.
fn summary(report: &Report, brief: &str) -> String {
    let mut out = brief.to_owned();
    let unit = &report.unit;
    let crates = unit.crates.iter().chain(&unit.test_crates);
    let crates = crates.map(|(name, krate)| (name, &krate.report));
    modules(&mut out, "Unit tests by module", crates);
    if let Some(gold) = &report.gold {
        modules(&mut out, "Gold fixtures by module", gold.all.crates.iter());
        for (name, slice) in gold.kinds.iter().chain(&gold.languages) {
            let _ = writeln!(out, "\n<details><summary>{name} fixtures by crate</summary>");
            let crates = slice.crates.iter();
            division_table(
                &mut out,
                "Crate",
                crates.map(|(name, krate)| (name.as_str(), krate.total)),
            );
            let _ = writeln!(out, "\n</details>");
            modules(&mut out, &format!("{name} fixtures by module"), slice.crates.iter());
        }
        let _ = writeln!(out, "\n### Modules of the analysis crates that no fixture reaches\n");
        if gold.unreached.is_empty() {
            let _ = writeln!(out, "None.");
        }
        for path in &gold.unreached {
            let _ = writeln!(out, "- `{path}`");
        }
    }
    out
}

fn lcov(files: &Files) -> String {
    let mut out = String::new();
    for (path, coverage) in files {
        let _ = writeln!(out, "SF:{path}");
        let lines = &coverage.lines;
        for line in &lines.all {
            let hit = u8::from(lines.hit.contains(line));
            let _ = writeln!(out, "DA:{line},{hit}");
        }
        let _ = writeln!(out, "LF:{}\nLH:{}", lines.all.len(), lines.hit.len());
        let _ = writeln!(out, "end_of_record");
    }
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const STYLE: &str = "<meta charset=\"utf-8\"><style>body{font-family:monospace}\
    td{padding:0 .6em}pre{margin:0}.hit{background:#dfd}.miss{background:#fdd}</style>";

/// An index of the modules of `files`, and a page for each with its source.
fn pages(root: &Path, out: &Path, files: &Files) -> Result<()> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let mut index = format!("{STYLE}<table><tr><th>Module<th>Lines<th>Regions<th>Functions");
    for (number, (path, coverage)) in files.iter().enumerate() {
        let [lines, regions, functions] = figures(coverage.figures());
        let _ = write!(
            index,
            "<tr><td><a href=\"{number}.html\">{}</a><td>{lines}<td>{regions}<td>{functions}",
            escape(path)
        );
        let source = std::fs::read_to_string(root.join(path)).unwrap_or_default();
        let mut page = format!("{STYLE}<h1>{}</h1>", escape(path));
        for (line, text) in source.lines().enumerate() {
            let line = u32::try_from(line).unwrap_or(u32::MAX).saturating_add(1);
            let class = if coverage.lines.hit.contains(&line) {
                "hit"
            } else if coverage.lines.all.contains(&line) {
                "miss"
            } else {
                ""
            };
            let _ = write!(page, "<pre class=\"{class}\">{line:5}  {}</pre>", escape(text));
        }
        let page_path = out.join(format!("{number}.html"));
        std::fs::write(&page_path, page)
            .with_context(|| format!("writing {}", page_path.display()))?;
    }
    std::fs::write(out.join("index.html"), index).context("writing the index")
}

/// Writes the reports to `out`, and returns the Markdown of the summary page.
pub(super) fn write(
    root: &Path,
    out: &Path,
    report: &Report,
    merged: &Merged,
    before: Option<&Report>,
    changed: Option<&Changed>,
) -> Result<String> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let brief = brief(report, before, changed);
    let summary = summary(report, &brief);
    let mut files = vec![
        ("report.json", serde_json::to_string_pretty(report)?),
        ("brief.md", brief),
        ("summary.md", summary.clone()),
        ("unit.lcov", lcov(&merged.unit)),
    ];
    pages(root, &out.join("html/unit"), &merged.unit)?;
    if report.gold.is_some() {
        files.push(("gold.lcov", lcov(&merged.gold)));
        pages(root, &out.join("html/gold"), &merged.gold)?;
    }
    for (name, text) in files {
        std::fs::write(out.join(name), text).with_context(|| format!("writing {name}"))?;
    }
    // The summary page of a run takes 1 MiB.
    Ok(if summary.len() < 1_000_000 {
        summary
    } else {
        std::fs::read_to_string(out.join("brief.md")).context("reading the short report")?
    })
}

#[cfg(test)]
mod tests {
    use super::super::combine::{Gold, Slice, Unit};
    use super::super::model::{Count, FileCoverage};
    use super::super::plan::Mode;
    use super::*;

    fn lines(covered: u64, total: u64) -> Figures {
        Figures {
            lines: Count { covered, total },
            ..Figures::default()
        }
    }

    fn report(mode: Mode, covered: u64) -> Report {
        let krate = UnitCrate {
            report: CrateReport {
                total: lines(covered, 10),
                modules: BTreeMap::new(),
            },
            tests: 4,
            seconds: 1.25,
        };
        Report {
            schema: 1,
            commit: format!("commit{covered}"),
            tree: "t".to_owned(),
            mode,
            unit: Unit {
                total: lines(covered, 10),
                crates: BTreeMap::from([("vlie-a".to_owned(), krate)]),
                test_crates: BTreeMap::new(),
            },
            gold: (mode == Mode::Full).then(|| Gold {
                all: Slice {
                    total: lines(9, 10),
                    crates: BTreeMap::new(),
                },
                ..Gold::default()
            }),
            integration_tests: BTreeMap::new(),
        }
    }

    #[test]
    fn a_lower_figure_is_said_at_the_top_and_the_sets_are_never_added() {
        let before = report(Mode::Full, 8);
        let text = brief(&report(Mode::Full, 5), Some(&before), None);
        let top = text.lines().take(5).collect::<Vec<_>>().join("\n");
        assert!(top.contains("[!WARNING]"), "{text}");
        assert!(top.contains("unit tests of vlie-a"), "{text}");
        assert!(text.contains("50.0% (5/10) | – | – | 80.0% (8/10) | 4 | 1.2 s"), "{text}");
        assert!(!text.contains("(14/20)"), "{text}");
        let higher = brief(&report(Mode::Full, 9), Some(&before), None);
        assert!(!higher.contains("[!WARNING]"), "{higher}");
    }

    #[test]
    fn a_pull_request_names_the_changed_lines_that_no_test_reaches() {
        let mut coverage = FileCoverage::default();
        for line in 1..=9 {
            coverage.lines.add(line, line == 2);
        }
        let unit = Files::from([("src/a.rs".to_owned(), coverage)]);
        let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n\
                    @@ -1,0 +2,4 @@ fn f() {\n+x\n@@ -9 +8 @@\n+y\n@@ -12,2 +40,0 @@\n\
                    +++ b/README.md\n@@ -0,0 +1 @@\n";
        let changed = changed_lines(diff, &unit);
        assert_eq!((changed.covered, changed.total), (1, 5));
        let text = brief(&report(Mode::Changed, 5), None, Some(&changed));
        assert!(text.contains("- `src/a.rs`: 3-5, 8"), "{text}");
        assert!(text.contains("Not measured"), "{text}");
    }

    #[test]
    fn the_files_of_both_reports_are_written() {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        std::fs::write(root.join("a.rs"), "fn a() {}\n// <b>\n").expect("a source");
        let mut coverage = FileCoverage::default();
        coverage.lines.add(1, true);
        let merged = Merged {
            unit: Files::from([("a.rs".to_owned(), coverage)]),
            gold: Files::new(),
        };
        let out = root.join("out");
        write(root, &out, &report(Mode::Full, 5), &merged, None, None).expect("written");
        let read = |name: &str| std::fs::read_to_string(out.join(name)).expect(name);
        assert_eq!(read("unit.lcov"), "SF:a.rs\nDA:1,1\nLF:1\nLH:1\nend_of_record\n");
        assert_eq!(read("gold.lcov"), "");
        assert!(read("html/unit/0.html").contains("// &lt;b&gt;"));
        assert!(read("summary.md").contains("Unit tests by module"));
    }
}
