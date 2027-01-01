// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The gold fixtures `verify --fast` and the CI of a pull request run. The
//! merge queue runs every one of them, so these keep to those the change is
//! likeliest to break:
//!
//! 1. the fixtures the change adds or edits, and those named in
//!    `VLIE_VERIFY_GOLD_EXTRA`;
//! 2. fixtures whose gold reports a diagnostic the changed Rust lines name;
//! 3. the themes of the changed modules (`MODULE_THEMES`);
//! 4. when a crate all diagnostics rest on changed, a fixed sample of every
//!    theme and all of `tests/pipeline/`, whose golds render every layer and
//!    so catch most changes made by accident.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result};

use super::scope::ChangeScope;

/// Fixture paths to run besides the selected ones, one on each line. A caller
/// that knows what failed in CI passes them; other lines are ignored.
const EXTRA_VAR: &str = "VLIE_VERIFY_GOLD_EXTRA";

/// The tree of valid programs whose golds render every layer.
const PIPELINE: &str = "tests/pipeline/";

/// Fixtures run for one diagnostic the change names.
const PER_DIAGNOSTIC: usize = 24;
/// The sample's fixtures of one theme: half the largest, half spread evenly.
const PER_THEME: usize = 6;
/// Fixtures chosen by steps 2 to 4 at most.
const LIMIT: usize = 1800;

/// Words in the path of a changed analysis source file, and the themes whose
/// diagnostics that code decides.
const MODULE_THEMES: &[(&str, &[&str])] = &[
    ("annotation", &["15-annotations"]),
    ("assign", &["08-", "21-"]),
    ("call", &["11-call-application"]),
    ("castab", &["08-type-compatibility"]),
    ("completion", &["20-reachability-and-returns"]),
    ("constant", &["10-type-inference", "15-annotations"]),
    ("convention", &["18-operators-and-conventions"]),
    ("definite", &["21-definite-assignment-and-finality"]),
    ("delegat", &["16-delegation"]),
    ("deprecat", &["30-deprecation-and-opt-in"]),
    ("exception", &["23-exceptions"]),
    ("exhaust", &["22-exhaustiveness"]),
    ("field_init", &["24-initialization-and-construction"]),
    ("finality", &["21-definite-assignment-and-finality"]),
    ("generic", &["09-generics-and-type-arguments"]),
    ("import", &["03-imports-and-packages"]),
    ("lambda", &["10-type-inference", "11-call-application"]),
    ("module_graph", &["25-modules"]),
    ("null", &["12-nullability", "46-nullness"]),
    ("operator", &["18-operators-and-conventions"]),
    ("overload", &["11-call-application"]),
    ("overrid", &["13-overriding-and-inheritance"]),
    ("reachab", &["20-reachability-and-returns"]),
    ("receiver", &["07-context-and-receivers"]),
    ("serial", &["31-serialization-rules"]),
    ("smart_cast", &["17-smart-casts"]),
    ("subtype", &["08-type-compatibility"]),
    ("switch", &["22-exhaustiveness"]),
    ("try_resources", &["23-exceptions"]),
    ("unused", &["29-", "50-unused-code"]),
    ("visib", &["04-visibility-and-access"]),
    ("when", &["22-exhaustiveness"]),
];

/// Whether `krate` is an analysis crate whose source paths `MODULE_THEMES`
/// maps to diagnostic themes.
fn is_analysis_crate(krate: &str) -> bool {
    matches!(
        krate,
        "vlie-name-resolution"
            | "vlie-name-completion"
            | "vlie-source-index"
            | "vlie-statement-flow"
            | "vlie-constant-evaluation"
            | "vlie-type-model"
            | "vlie-workspace-type-index"
            | "vlie-extension-declarations"
    ) || krate.starts_with("vlie-analysis")
        || krate.starts_with("vlie-cfg-")
        || krate.starts_with("vlie-declaration")
        || krate.starts_with("vlie-item-")
        || krate.starts_with("vlie-hir-")
        || krate.starts_with("vlie-inference-")
        || krate.starts_with("vlie-type-")
}

/// One fixture with a gold sidecar.
struct Fixture {
    /// From the workspace root with `/`, which is also its test name.
    path: String,
    size: u64,
    /// The codes and names of the diagnostics its gold lists.
    diagnostics: BTreeSet<String>,
}

/// The fixtures to run for `scope`, whose changed Rust lines are `diff`.
pub(super) fn select(root: &Path, scope: &ChangeScope, diff: &str) -> Result<BTreeSet<String>> {
    let extra = std::env::var(EXTRA_VAR).unwrap_or_default();
    Ok(choose(&fixtures(root)?, scope, diff, &extra))
}

/// Every fixture of the diagnostics runner.
pub fn all(root: &Path) -> Result<BTreeSet<String>> {
    Ok(fixtures(root)?
        .into_iter()
        .map(|fixture| fixture.path)
        .collect())
}

fn fixtures(root: &Path) -> Result<Vec<Fixture>> {
    let mut fixtures = Vec::new();
    for tree in ["tests/diagnostics", "tests/pipeline"] {
        collect(root, tree, &mut fixtures)?;
    }
    Ok(fixtures)
}

fn choose(fixtures: &[Fixture], scope: &ChangeScope, diff: &str, extra: &str) -> BTreeSet<String> {
    let asked: BTreeSet<&str> = scope
        .files
        .iter()
        .map(|path| path.strip_suffix(".gold").unwrap_or(path))
        .chain(extra.lines().map(|line| {
            let line = line.trim();
            line.rsplit_once("::").map_or(line, |(_, path)| path)
        }))
        .collect();
    let mut chosen: BTreeSet<&str> = BTreeSet::new();

    let mut reporting: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for fixture in fixtures {
        for diagnostic in &fixture.diagnostics {
            reporting.entry(diagnostic).or_default().push(&fixture.path);
        }
    }
    for word in words(diff) {
        if let Some(paths) = reporting.get(word) {
            chosen.extend(spread(paths, PER_DIAGNOSTIC));
        }
    }

    let mut themes = scope.gold_filters.clone();
    if scope.run_all_diagnostics {
        themes.insert(PIPELINE.to_owned());
    }
    // A theme named by a changed fixture runs that fixture only.
    themes.retain(|theme| !theme.starts_with("tests/diagnostics/"));
    for path in &scope.files {
        let Some((crate_dir, module)) = path
            .strip_prefix("crates/")
            .and_then(|rest| rest.split_once("/src/"))
        else {
            continue;
        };
        let krate = crate_dir.rsplit('/').next().unwrap_or(crate_dir);
        if is_analysis_crate(krate) {
            for (word, of_module) in MODULE_THEMES {
                if module.contains(word) {
                    themes.extend(of_module.iter().map(|theme| (*theme).to_owned()));
                }
            }
        }
    }
    chosen.extend(
        fixtures
            .iter()
            .filter(|fixture| {
                let theme = theme(&fixture.path);
                themes
                    .iter()
                    .any(|t| theme.starts_with(t) || fixture.path.starts_with(t))
            })
            .map(|fixture| fixture.path.as_str()),
    );

    if scope.run_all_diagnostics {
        let mut by_theme: BTreeMap<&str, Vec<&Fixture>> = BTreeMap::new();
        for fixture in fixtures {
            let dir = fixture.path.rsplit_once('/').map_or("", |(dir, _)| dir);
            by_theme.entry(dir).or_default().push(fixture);
        }
        for mut of_theme in by_theme.into_values() {
            let paths: Vec<_> = of_theme.iter().map(|f| f.path.as_str()).collect();
            chosen.extend(spread(&paths, PER_THEME / 2));
            of_theme.sort_by_key(|fixture| std::cmp::Reverse(fixture.size));
            chosen.extend(of_theme.iter().take(PER_THEME / 2).map(|f| f.path.as_str()));
        }
    }

    let chosen: Vec<_> = chosen.into_iter().collect();
    spread(&chosen, LIMIT)
        .chain(
            fixtures
                .iter()
                .map(|fixture| fixture.path.as_str())
                .filter(|path| asked.contains(path)),
        )
        .map(str::to_owned)
        .collect()
}

/// At most `limit` of `items`, evenly spaced, the same ones on every run.
fn spread<'a>(items: &[&'a str], limit: usize) -> impl Iterator<Item = &'a str> {
    let taken = items.len().min(limit);
    (0..taken).map(move |index| items[index * items.len() / taken])
}

/// `08-type-compatibility` of `tests/diagnostics/java/08-type-compatibility/Box.java`.
fn theme(path: &str) -> &str {
    path.split('/').nth(3).unwrap_or_default()
}

/// The words of the lines `diff` adds or removes.
fn words(diff: &str) -> BTreeSet<&str> {
    diff.lines()
        .filter(|line| line.starts_with(['+', '-']))
        .flat_map(|line| line.split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| word.len() > 3)
        .collect()
}

fn collect(root: &Path, dir: &str, out: &mut Vec<Fixture>) -> Result<()> {
    let mut entries = std::fs::read_dir(root.join(dir))
        .with_context(|| format!("reading {dir}"))?
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = format!("{dir}/{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            collect(root, &path, out)?;
        } else if [".java", ".kt", ".kts"]
            .iter()
            .any(|end| path.ends_with(end))
        {
            let gold = std::fs::read(root.join(format!("{path}.gold"))).unwrap_or_default();
            out.push(Fixture {
                diagnostics: reported(&String::from_utf8_lossy(&gold)),
                size: entry.metadata()?.len(),
                path,
            });
        }
    }
    Ok(())
}

/// The codes and names a gold's `## Diagnostics` block lists: `J08004` and
/// `ArrayRequired`.
fn reported(gold: &str) -> BTreeSet<String> {
    let block = gold
        .split_once("\n## Diagnostics")
        .map_or("", |(_, block)| block);
    let block = block.split_once("\n## ").map_or(block, |(block, _)| block);
    block
        .lines()
        .filter_map(|line| {
            let mut columns = line.split_whitespace();
            let code = columns.next()?;
            let digits = code.strip_prefix(['J', 'K'])?;
            (digits.len() == 5 && digits.bytes().all(|b| b.is_ascii_digit()))
                .then(|| [Some(code), columns.next()])
        })
        .flatten()
        .flatten()
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::graph::WorkspaceGraph;
    use super::*;

    fn fixture(path: &str, size: u64, diagnostics: &[&str]) -> Fixture {
        Fixture {
            path: path.to_owned(),
            size,
            diagnostics: diagnostics.iter().map(|d| (*d).to_owned()).collect(),
        }
    }

    /// Forty fixtures in each of three themes; `Typed_*` report `J08004`.
    fn fixtures() -> Vec<Fixture> {
        (0..40)
            .flat_map(|n| {
                [
                    fixture(
                        &format!("tests/diagnostics/java/08-type-compatibility/Typed_{n:02}.java"),
                        n,
                        &["J08004", "ArrayRequired"],
                    ),
                    fixture(
                        &format!("tests/diagnostics/kotlin/17-smart-casts/Cast_{n:02}.kt"),
                        n,
                        &["K17001"],
                    ),
                    fixture(
                        &format!("tests/pipeline/java/01-expressions/Valid_{n:02}.java"),
                        n,
                        &[],
                    ),
                ]
            })
            .collect()
    }

    fn chosen(files: &[&str], core: bool, diff: &str, extra: &str) -> BTreeSet<String> {
        let graph = WorkspaceGraph::new(Vec::new());
        let files = files.iter().map(|f| (*f).to_owned()).collect();
        let mut scope = ChangeScope::classify(&graph, files, true);
        scope.run_all_diagnostics = core;
        choose(&fixtures(), &scope, diff, extra)
    }

    #[test]
    fn a_changed_fixture_or_gold_runs_alone() {
        let path = "tests/diagnostics/java/08-type-compatibility/Typed_07.java";
        let expected = BTreeSet::from([path.to_owned()]);
        assert_eq!(chosen(&[path], false, "", ""), expected);
        assert_eq!(chosen(&[&format!("{path}.gold")], false, "", ""), expected);
    }

    #[test]
    fn a_named_diagnostic_runs_fixtures_that_report_it() {
        for diff in [
            "+    DiagnosticKind::ArrayRequired,",
            "-    // J08004 for a primitive",
        ] {
            let chosen = chosen(&["crates/app/vlie-lsp/src/lib.rs"], false, diff, "");
            assert_eq!(chosen.len(), PER_DIAGNOSTIC);
            assert!(chosen.iter().all(|path| path.contains("Typed_")));
        }
        let context = "     DiagnosticKind::ArrayRequired,";
        assert!(chosen(&[], false, context, "").is_empty());
    }

    #[test]
    fn a_changed_module_runs_its_theme() {
        let chosen = chosen(
            &["crates/infer/vlie-inference-expressions/src/smart_casts.rs"],
            false,
            "",
            "",
        );
        assert_eq!(chosen.len(), 40);
        assert!(chosen.iter().all(|path| path.contains("17-smart-casts")));
    }

    #[test]
    fn a_core_change_samples_every_theme_and_runs_the_pipeline_tree() {
        let chosen = chosen(
            &["crates/frontend/vlie-type-model/src/lib.rs"],
            true,
            "",
            "",
        );
        assert_eq!(chosen.len(), 2 * PER_THEME + 40);
        for largest in ["Typed_39.java", "Cast_39.kt"] {
            assert!(chosen.iter().any(|path| path.ends_with(largest)));
        }
    }

    #[test]
    fn failures_from_ci_run_again_and_unknown_names_are_ignored() {
        let extra = "edit::tests/diagnostics/kotlin/17-smart-casts/Cast_01.kt\n\
                     tests/pipeline/java/01-expressions/Valid_02.java\n\
                     vlie-declaration-tests::it collector::works\n";
        assert_eq!(
            chosen(&[], false, "", extra),
            BTreeSet::from([
                "tests/diagnostics/kotlin/17-smart-casts/Cast_01.kt".to_owned(),
                "tests/pipeline/java/01-expressions/Valid_02.java".to_owned(),
            ])
        );
    }

    #[test]
    fn a_gold_lists_codes_and_names_of_its_diagnostics_only() {
        let gold = "## Source\nJ01001 Fake\n\n## Diagnostics\n  (count: 1)\n\
                    J08004    ArrayRequired   Array required.  2:52..2:56    \"b\"\n";
        assert_eq!(
            reported(gold),
            BTreeSet::from(["J08004".to_owned(), "ArrayRequired".to_owned()])
        );
    }

    #[test]
    fn a_changed_script_fixture_runs() {
        let root = vlie_xtask_core::workspace::workspace_root().expect("workspace root");
        let script = "tests/diagnostics/kotlin/16-delegation/\
                      UnnamedDelegatedProperty_script_property.kts";
        let graph = WorkspaceGraph::new(Vec::new());
        let scope = ChangeScope::classify(&graph, vec![format!("{script}.gold")], true);
        let chosen = select(&root, &scope, "").expect("fixtures");
        assert_eq!(chosen, BTreeSet::from([script.to_owned()]));
    }

    #[test]
    fn every_mapped_theme_has_fixtures() {
        let root = vlie_xtask_core::workspace::workspace_root().expect("workspace root");
        let fixtures = super::fixtures(&root).expect("fixtures");
        for (word, themes) in MODULE_THEMES {
            for name in *themes {
                assert!(
                    fixtures.iter().any(|f| theme(&f.path).starts_with(name)),
                    "`{word}` maps to `{name}`, which holds no fixture"
                );
            }
        }
    }
}
