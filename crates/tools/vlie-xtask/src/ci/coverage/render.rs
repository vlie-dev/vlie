// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Writes the reports: `report.json`, the Markdown of the summary page, an
//! LCOV file for each report, and pages to browse.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use super::combine::{CrateReport, Division, Gold, Merged, Report, Slice, UnitCrate};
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

/// The figures of a crate in the unit report, of the product or the tools.
fn unit_of<'a>(report: &'a Report, name: &str) -> Option<&'a CrateReport> {
    let unit = &report.unit;
    let found = unit.crates.get(name).or_else(|| unit.test_crates.get(name));
    found.map(|krate| &krate.report)
}

/// The most things that the warning names one by one.
const NAMED: usize = 20;

/// Notes what of one crate, and of its modules, is covered less than before.
fn lowered_crate(
    lowered: &mut Vec<String>,
    of: &str,
    name: &str,
    now: &CrateReport,
    then: &CrateReport,
) {
    if now.total.is_lower_than(then.total) {
        lowered.push(format!("{of} of {name}"));
    }
    for (module, figures) in &now.modules {
        if then
            .modules
            .get(module)
            .is_some_and(|then| figures.is_lower_than(*then))
        {
            lowered.push(format!("{of} of {module}"));
        }
    }
}

fn lowered_slice(lowered: &mut Vec<String>, of: &str, now: &Slice, then: &Slice) {
    if now.total.is_lower_than(then.total) {
        lowered.push(format!("{of}, in total"));
    }
    for (name, now) in &now.crates {
        if let Some(then) = then.crates.get(name) {
            lowered_crate(lowered, of, name, now, then);
        }
    }
}

/// What is covered less than in `before`: every figure of every division.
fn lowered(report: &Report, before: &Report) -> Vec<String> {
    let mut lowered = Vec::new();
    // The total of a run that measured some crates compares with nothing.
    if report.mode == before.mode && report.unit.total.is_lower_than(before.unit.total) {
        lowered.push("unit tests, in total".to_owned());
    }
    for (name, now) in report.unit.crates.iter().chain(&report.unit.test_crates) {
        if let Some(then) = unit_of(before, name) {
            lowered_crate(&mut lowered, "unit tests", name, &now.report, then);
        }
    }
    if let (Some(now), Some(then)) = (&report.gold, &before.gold) {
        lowered_slice(&mut lowered, "gold fixtures", &now.all, &then.all);
        let groups = [(&now.kinds, &then.kinds), (&now.languages, &then.languages)];
        for (now, then) in groups {
            for (name, now) in now {
                if let Some(then) = then.get(name) {
                    lowered_slice(&mut lowered, &format!("{name} fixtures"), now, then);
                }
            }
        }
    }
    lowered
}

fn row(out: &mut String, cells: &[String]) {
    // Writing to a string can't fail.
    let _ = writeln!(out, "| {} |", cells.join(" | "));
}

/// The head of a table of figures, with a column for each earlier figure when
/// `compared`.
fn header(out: &mut String, first: &str, compared: bool, last: &[&str]) {
    let mut cells = vec![first.to_owned()];
    for figure in ["Lines", "Regions", "Functions"] {
        cells.push(figure.to_owned());
        if compared {
            cells.push(format!("{figure} before"));
        }
    }
    cells.extend(last.iter().map(|cell| (*cell).to_owned()));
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

/// The cells of `now` and, when `compared`, beside each that of `then`.
fn cells(name: &str, now: Figures, compared: bool, then: Option<Figures>) -> Vec<String> {
    let then = then.map_or_else(|| ["–"; 3].map(str::to_owned), figures);
    let mut cells = vec![name.to_owned()];
    for (now, then) in figures(now).into_iter().zip(then) {
        cells.push(now);
        if compared {
            cells.push(then);
        }
    }
    cells
}

fn unit_table(
    out: &mut String,
    crates: &BTreeMap<String, UnitCrate>,
    before: Option<&Report>,
    total: Option<(Figures, Option<Figures>)>,
) {
    let compared = before.is_some();
    header(out, "Crate", compared, &["Tests", "Time"]);
    for (name, krate) in crates {
        let then = before.and_then(|before| unit_of(before, name));
        let mut row_cells = cells(name, krate.report.total, compared, then.map(|c| c.total));
        row_cells.push(krate.tests.to_string());
        row_cells.push(format!("{:.1} s", krate.seconds));
        row(out, &row_cells);
    }
    if let Some((total, then)) = total {
        let mut row_cells = cells("**Workspace**", total, compared, then);
        row_cells.extend([String::new(), String::new()]);
        row(out, &row_cells);
    }
}

/// The rows of a table: a name, its figures and those it had before.
fn table(
    out: &mut String,
    first: &str,
    compared: bool,
    rows: impl Iterator<Item = (String, Figures, Option<Figures>)>,
) {
    header(out, first, compared, &[]);
    for (name, now, then) in rows {
        row(out, &cells(&name, now, compared, then));
    }
}

/// The crates of a division with the earlier figures of each.
fn crate_rows<'a>(
    now: &'a Division,
    then: Option<&'a Slice>,
) -> impl Iterator<Item = (String, Figures, Option<Figures>)> + 'a {
    now.iter().map(move |(name, krate)| {
        let then = then.and_then(|then| then.crates.get(name));
        (name.clone(), krate.total, then.map(|then| then.total))
    })
}

/// A folded table of the modules of `crates`.
fn modules<'a>(
    out: &mut String,
    title: &str,
    compared: bool,
    crates: impl Iterator<Item = (&'a CrateReport, Option<&'a CrateReport>)>,
) {
    let _ = writeln!(out, "\n<details><summary>{title}</summary>");
    let rows = crates.flat_map(|(now, then)| {
        now.modules.iter().map(move |(module, figures)| {
            let then = then.and_then(|then| then.modules.get(module));
            (module.clone(), *figures, then.copied())
        })
    });
    table(out, "Module", compared, rows);
    let _ = writeln!(out, "\n</details>");
}

/// The Markdown without the tables of the modules, which the report of a CI
/// run takes over.
fn brief(report: &Report, before: Option<&Report>, changed: Option<&Changed>) -> String {
    let mut out = "## Test coverage\n".to_owned();
    if let Some(before) = before {
        let mut lowered = lowered(report, before);
        if !lowered.is_empty() {
            let more = lowered.len().saturating_sub(NAMED);
            lowered.truncate(NAMED);
            if more > 0 {
                lowered.push(format!("{more} more"));
            }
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
        let full = report.mode == vlie_xtask_verify::verify::coverage_plan::Mode::Full;
        let then = before
            .filter(|b| b.mode == report.mode)
            .map(|b| b.unit.total);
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
        let compared = then.is_some();
        let workspace = (
            "**Workspace**".to_owned(),
            gold.all.total,
            then.map(|then| then.all.total),
        );
        let crates = crate_rows(&gold.all.crates, then.map(|then| &then.all));
        table(&mut out, "Crate", compared, crates.chain([workspace]));
        let kinds = gold.kinds.iter().chain(&gold.languages);
        let kinds = kinds.map(|(name, slice)| {
            let then = then.and_then(|then| slice_of(then, name));
            (name.clone(), slice.total, then.map(|then| then.total))
        });
        table(&mut out, "Fixtures", compared, kinds);
    } else {
        let _ = writeln!(
            out,
            "\nNot measured: this run takes only some of the fixtures."
        );
    }
    let tests: u64 = report.integration_tests.values().sum();
    let crates = report.integration_tests.iter();
    let crates: Vec<_> = crates.map(|(name, n)| format!("{name} {n}")).collect();
    let _ = writeln!(
        out,
        "\nIntegration tests of the measured crates, counted in neither report: {tests} ({}).",
        crates.join(", ")
    );
    out
}

/// The slice of a kind or a language of fixtures.
fn slice_of<'a>(gold: &'a Gold, name: &str) -> Option<&'a Slice> {
    gold.kinds.get(name).or_else(|| gold.languages.get(name))
}

/// The whole Markdown: [`brief`] and the tables by module.
fn summary(report: &Report, before: Option<&Report>, brief: &str) -> String {
    let mut out = brief.to_owned();
    let compared = before.is_some();
    let unit = &report.unit;
    let sections = [
        ("Unit tests by module", &unit.crates),
        ("Tools for tests by module", &unit.test_crates),
    ];
    for (title, crates) in sections {
        let crates = crates.iter().map(|(name, krate)| {
            let then = before.and_then(|before| unit_of(before, name));
            (&krate.report, then)
        });
        modules(&mut out, title, compared, crates);
    }
    let Some(gold) = &report.gold else {
        return out;
    };
    let then = before.and_then(|before| before.gold.as_ref());
    let compared = then.is_some();
    let all = (
        "Gold fixtures".to_owned(),
        &gold.all,
        then.map(|then| &then.all),
    );
    let slices = gold.kinds.iter().chain(&gold.languages);
    let slices = slices.map(|(name, slice)| {
        let then = then.and_then(|then| slice_of(then, name));
        (format!("{name} fixtures"), slice, then)
    });
    for (title, slice, then) in std::iter::once(all).chain(slices) {
        let _ = writeln!(out, "\n<details><summary>{title} by crate</summary>");
        table(&mut out, "Crate", compared, crate_rows(&slice.crates, then));
        let _ = writeln!(out, "\n</details>");
        let crates = slice.crates.iter().map(|(name, krate)| {
            let then = then.and_then(|then| then.crates.get(name));
            (krate, then)
        });
        modules(&mut out, &format!("{title} by module"), compared, crates);
    }
    let _ = writeln!(
        out,
        "\n### Modules of the analysis crates that no fixture reaches\n"
    );
    if gold.unreached.is_empty() {
        let _ = writeln!(out, "None.");
    }
    for path in &gold.unreached {
        let _ = writeln!(out, "- `{path}`");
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
            let _ = write!(
                page,
                "<pre class=\"{class}\">{line:5}  {}</pre>",
                escape(text)
            );
        }
        let page_path = out.join(format!("{number}.html"));
        std::fs::write(&page_path, page)
            .with_context(|| format!("writing {}", page_path.display()))?;
    }
    std::fs::write(out.join("index.html"), index).context("writing the index")
}

/// The summary page of a run takes 1 MiB, so a longer report gives way to
/// the one without the modules.
pub(super) fn page(reports: &Path) -> Result<String> {
    let read = |name: &str| {
        std::fs::read_to_string(reports.join(name)).with_context(|| format!("reading {name}"))
    };
    let summary = read("summary.md")?;
    Ok(if summary.len() < 1_000_000 {
        summary
    } else {
        read("brief.md")?
    })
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
    let summary = summary(report, before, &brief);
    let mut files = vec![
        ("report.json", serde_json::to_string_pretty(report)?),
        ("brief.md", brief),
        ("summary.md", summary),
        ("unit.lcov", lcov(&merged.unit)),
        ("tools.lcov", lcov(&merged.tools)),
    ];
    pages(root, &out.join("html/unit"), &merged.unit)?;
    pages(root, &out.join("html/tools"), &merged.tools)?;
    if report.gold.is_some() {
        files.push(("gold.lcov", lcov(&merged.gold)));
        pages(root, &out.join("html/gold"), &merged.gold)?;
    }
    for (name, text) in files {
        std::fs::write(out.join(name), text).with_context(|| format!("writing {name}"))?;
    }
    page(out)
}

#[cfg(test)]
mod tests {
    use super::super::combine::Unit;
    use super::super::model::{Count, FileCoverage};
    use vlie_xtask_verify::verify::coverage_plan::Mode;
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
        let row = "| vlie-a | 50.0% (5/10) | 80.0% (8/10) | – | – | – | – | 4 | 1.2 s |";
        assert!(text.contains(row), "{text}");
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
            unit: Files::from([("a.rs".to_owned(), coverage.clone())]),
            tools: Files::from([("tool.rs".to_owned(), coverage)]),
            gold: Files::new(),
        };
        let out = root.join("out");
        write(root, &out, &report(Mode::Full, 5), &merged, None, None).expect("written");
        let read = |name: &str| std::fs::read_to_string(out.join(name)).expect(name);
        assert_eq!(
            read("unit.lcov"),
            "SF:a.rs\nDA:1,1\nLF:1\nLH:1\nend_of_record\n"
        );
        assert_eq!(read("gold.lcov"), "");
        assert!(read("tools.lcov").starts_with("SF:tool.rs\n"));
        assert!(!read("html/unit/index.html").contains("tool.rs"));
        assert!(read("html/unit/0.html").contains("// &lt;b&gt;"));
        assert!(read("summary.md").contains("Unit tests by module"));
    }

    /// A fall of the regions or functions alone, in a module of one kind of
    /// fixture, is said and shown beside the earlier figure.
    #[test]
    fn every_figure_of_every_division_is_compared() {
        let with = |covered: u64| {
            let figures = Figures {
                lines: Count {
                    covered: 5,
                    total: 5,
                },
                regions: Count { covered, total: 9 },
                functions: Count { covered, total: 9 },
            };
            let mut report = report(Mode::Full, 5);
            let slice = Slice {
                total: figures,
                crates: BTreeMap::from([(
                    "vlie-a".to_owned(),
                    CrateReport {
                        total: figures,
                        modules: BTreeMap::from([("m.rs".to_owned(), figures)]),
                    },
                )]),
            };
            report.gold = Some(Gold {
                kinds: BTreeMap::from([("layers".to_owned(), slice)]),
                ..Gold::default()
            });
            report
        };
        let (before, now) = (with(8), with(7));
        let text = summary(&now, Some(&before), &brief(&now, Some(&before), None));
        assert!(text.contains("layers fixtures of m.rs"), "{text}");
        let row = "| m.rs | 100.0% (5/5) | 100.0% (5/5) | 77.7% (7/9) | 88.8% (8/9) | \
                   77.7% (7/9) | 88.8% (8/9) |";
        assert!(text.contains(row), "{text}");
    }
}
