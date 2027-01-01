// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Writes the reports: `report.json`, the Markdown of the summary page, an
//! LCOV file for each report, and pages to browse.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use super::combine::{CrateReport, Division, Gold, Merged, Report, Slice, UnitCrate};
use super::comparison::{self, unit_reports};
use super::model::{Figures, Files};

/// The changed lines that hold code, and those that no unit test reaches.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changed {
    pub covered: u64,
    pub total: u64,
    pub unreached: BTreeMap<String, BTreeSet<u32>>,
}

/// The lines that `diff`, made without context, adds or changes, as far as
/// `unit` has them as code.
pub fn changed_lines(diff: &str, unit: &Files) -> Changed {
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

/// Earlier values are shown beside the existing report figures only when its
/// inventory agrees with the comparable unit-only figures.
fn unit_of<'a>(now: &'a Report, before: &'a Report, name: &str) -> Option<&'a CrateReport> {
    let (now_evidence, then_evidence) = unit_reports(now, Some(before), name)?;
    let reported = |report: &'a Report| {
        report
            .unit
            .crates
            .get(name)
            .or_else(|| report.unit.test_crates.get(name))
            .map(|krate| &krate.report)
    };
    (reported(now)? == now_evidence && reported(before)? == then_evidence).then_some(then_evidence)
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

fn lowered_slice(
    lowered: &mut Vec<String>,
    of: &str,
    now: &Slice,
    then: &Slice,
    report: &Report,
    before: &Report,
) {
    if now.crates.keys().eq(then.crates.keys())
        && now
            .crates
            .keys()
            .all(|name| comparison::same_crate(report, before, name))
        && now.total.is_lower_than(then.total)
    {
        lowered.push(format!("{of}, in total"));
    }
    for (name, now) in &now.crates {
        if comparison::same_crate(report, before, name)
            && let Some(then) = then.crates.get(name)
        {
            lowered_crate(lowered, of, name, now, then);
        }
    }
}

/// What is covered less by identical unit-test and gold fixture sets.
fn lowered(report: &Report, before: &Report) -> Vec<String> {
    let mut lowered = Vec::new();
    let matched = comparison::compare(report, Some(before));
    if matched.current.is_lower_than(matched.baseline) {
        lowered.push("unit tests, in comparable crates".to_owned());
    }
    for name in report
        .unit
        .crates
        .keys()
        .chain(report.unit.test_crates.keys())
    {
        if let Some((now, then)) = unit_reports(report, Some(before), name) {
            lowered_crate(&mut lowered, "unit tests", name, now, then);
        }
    }
    if let (Some(now_gold), Some(then_gold)) = (&report.gold, &before.gold) {
        if comparison::gold_comparable(report, before, "all") {
            lowered_slice(
                &mut lowered,
                "gold fixtures",
                &now_gold.all,
                &then_gold.all,
                report,
                before,
            );
        }
        let groups = [
            ("kind", &now_gold.kinds, &then_gold.kinds),
            ("language", &now_gold.languages, &then_gold.languages),
        ];
        for (kind, now, then) in groups {
            for (name, now) in now {
                if comparison::gold_comparable(report, before, &format!("{kind}:{name}"))
                    && let Some(then) = then.get(name)
                {
                    lowered_slice(
                        &mut lowered,
                        &format!("{name} fixtures"),
                        now,
                        then,
                        report,
                        before,
                    );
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
    report: &Report,
    before: Option<&Report>,
    total: Option<(Figures, Option<Figures>)>,
) {
    let compared = before.is_some();
    header(out, "Crate", compared, &["Tests", "Time"]);
    for (name, krate) in crates {
        let then = before.and_then(|before| unit_of(report, before, name));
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
    report: &'a Report,
    before: Option<&'a Report>,
) -> impl Iterator<Item = (String, Figures, Option<Figures>)> + 'a {
    now.iter().map(move |(name, krate)| {
        let then = then
            .filter(|_| before.is_some_and(|before| comparison::same_crate(report, before, name)))
            .and_then(|then| then.crates.get(name));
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
pub fn brief(report: &Report, before: Option<&Report>, changed: Option<&Changed>) -> String {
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
    let matched = comparison::compare(report, before);
    let _ = writeln!(out, "\n**{}**", matched.label());
    if !report.damaged_profiles.is_empty() {
        let _ = writeln!(out, "\n### Jobs with damaged coverage profiles\n");
        for (job, count) in &report.damaged_profiles {
            let suffix = if *count == 1 { "" } else { "s" };
            let _ = writeln!(
                out,
                "- {job}: measured with {count} damaged profile{suffix}"
            );
        }
    }
    if !matched.comparable.is_empty() {
        let rows = matched
            .comparable
            .iter()
            .map(|(name, (now, then))| (name.clone(), *now, Some(*then)));
        let _ = writeln!(out, "\n### Comparable unit-test coverage");
        table(
            &mut out,
            "Crate",
            true,
            rows.chain([(
                "**Comparable crates**".to_owned(),
                matched.current,
                Some(matched.baseline),
            )]),
        );
    }
    if !matched.unavailable.is_empty() {
        let _ = writeln!(out, "\nNot comparable:");
        for (name, reason) in &matched.unavailable {
            let _ = writeln!(out, "- `{name}` — {}.", reason.description());
        }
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
        let matched = comparison::compare(report, before);
        let then = before
            .filter(|b| {
                b.mode == report.mode
                    && matched.unavailable.is_empty()
                    && matched.comparable.len() == report.unit.crates.len()
                    && b.unit.crates.len() == report.unit.crates.len()
                    && matched.current == report.unit.total
                    && matched.baseline == b.unit.total
            })
            .map(|b| b.unit.total);
        let total = full.then_some((report.unit.total, then));
        unit_table(&mut out, &report.unit.crates, report, before, total);
    }
    if !report.unit.test_crates.is_empty() {
        let _ = writeln!(out, "\n#### Tools for tests, not part of the product");
        unit_table(&mut out, &report.unit.test_crates, report, before, None);
    }
    let _ = writeln!(out, "\n### Gold fixtures");
    if let Some(gold) = &report.gold {
        let before_gold = before.and_then(|before| before.gold.as_ref());
        let compared = before_gold.is_some();
        let then = before_gold.filter(|_| {
            before.is_some_and(|before| comparison::gold_comparable(report, before, "all"))
        });
        let workspace = (
            "**Workspace**".to_owned(),
            gold.all.total,
            then.filter(|then| same_division(&gold.all, &then.all, report, before))
                .map(|then| then.all.total),
        );
        let crates = crate_rows(&gold.all.crates, then.map(|then| &then.all), report, before);
        table(&mut out, "Crate", compared, crates.chain([workspace]));
        let kinds = [("kind", &gold.kinds), ("language", &gold.languages)]
            .into_iter()
            .flat_map(|(kind, slices)| {
                slices.iter().map(move |(name, slice)| {
                    let then = before_gold
                        .filter(|_| {
                            before.is_some_and(|before| {
                                comparison::gold_comparable(
                                    report,
                                    before,
                                    &format!("{kind}:{name}"),
                                )
                            })
                        })
                        .and_then(|then| slice_of(then, name))
                        .filter(|then| same_division(slice, then, report, before));
                    (name.clone(), slice.total, then.map(|then| then.total))
                })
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
        "\nIntegration tests of the measured crates, included in unit coverage: {tests} ({}).",
        crates.join(", ")
    );
    out
}

/// Aggregate gold figures compare only for identical crate sets.
fn same_division(now: &Slice, then: &Slice, report: &Report, before: Option<&Report>) -> bool {
    now.crates.keys().eq(then.crates.keys())
        && before.is_some_and(|before| {
            now.crates
                .keys()
                .all(|name| comparison::same_crate(report, before, name))
        })
}

/// The slice of a kind or a language of fixtures.
fn slice_of<'a>(gold: &'a Gold, name: &str) -> Option<&'a Slice> {
    gold.kinds.get(name).or_else(|| gold.languages.get(name))
}

/// The whole Markdown: [`brief`] and the tables by module.
pub fn summary(report: &Report, before: Option<&Report>, brief: &str) -> String {
    let mut out = brief.to_owned();
    let compared = before.is_some();
    let unit = &report.unit;
    let sections = [
        ("Unit tests by module", &unit.crates),
        ("Tools for tests by module", &unit.test_crates),
    ];
    for (title, crates) in sections {
        let crates = crates.iter().map(|(name, krate)| {
            let then = before.and_then(|before| unit_of(report, before, name));
            (&krate.report, then)
        });
        modules(&mut out, title, compared, crates);
    }
    let Some(gold) = &report.gold else {
        return out;
    };
    let before_gold = before.and_then(|before| before.gold.as_ref());
    let compared = before_gold.is_some();
    let all = ("Gold fixtures".to_owned(), "all".to_owned(), &gold.all);
    let slices = [("kind", &gold.kinds), ("language", &gold.languages)]
        .into_iter()
        .flat_map(|(kind, slices)| {
            slices.iter().map(move |(name, slice)| {
                (format!("{name} fixtures"), format!("{kind}:{name}"), slice)
            })
        });
    for (title, key, slice) in std::iter::once(all).chain(slices) {
        let then = before_gold
            .filter(|_| {
                before.is_some_and(|before| comparison::gold_comparable(report, before, &key))
            })
            .and_then(|then| {
                if key == "all" {
                    Some(&then.all)
                } else {
                    key.split_once(':')
                        .and_then(|(_, name)| slice_of(then, name))
                }
            });
        let _ = writeln!(out, "\n<details><summary>{title} by crate</summary>");
        table(
            &mut out,
            "Crate",
            compared,
            crate_rows(&slice.crates, then, report, before),
        );
        let _ = writeln!(out, "\n</details>");
        let crates = slice.crates.iter().map(|(name, krate)| {
            let then = then
                .filter(|_| {
                    before.is_some_and(|before| comparison::same_crate(report, before, name))
                })
                .and_then(|then| then.crates.get(name));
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
pub fn page(reports: &Path) -> Result<String> {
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
pub fn write(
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
