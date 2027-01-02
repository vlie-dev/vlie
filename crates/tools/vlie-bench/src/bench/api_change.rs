// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One change of a Java API in three mixed Java and Kotlin projects, made by
//! one verified script transaction and by text edits, each judged by the
//! project's own javac and kotlinc (REQ-1418).
//!
//! Every project is copied from the corpus checkout, so the checkout stays as
//! downloaded. The build compiles main and test sources three times: before,
//! after the transaction, and after the text edits.

pub mod text;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::Value;
use walkdir::WalkDir;

use super::probe::{benchmark_binary, workspace_root};
use text::{Added, TextChange};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};

#[derive(Args)]
pub(super) struct ApiChangeArgs {
    /// Measure this project only: `awaitility`, `logbook` or `jdbi`.
    #[arg(long)]
    project: Option<String>,
    /// Name of the saved record.
    #[arg(long, default_value = "api-change")]
    label: String,
}

/// A project, the API change made in it, and how its build compiles it. Each
/// one has other uses of its method: calls in both languages, overrides in
/// both, or overrides in both with method references.
pub struct Scenario {
    project: &'static str,
    /// The method, as `tx.change_signature` selects it.
    target: &'static str,
    change: TextChange<'static>,
    /// How many parameters the method has, which the change keeps.
    parameters: usize,
    /// The build's options: the profile that has the Kotlin module, without
    /// the Groovy and Scala modules, whose compilers don't run on the pinned
    /// JDK.
    maven: &'static [&'static str],
}

const SCENARIOS: &[Scenario] = &[
    Scenario {
        project: "awaitility",
        target: "org.awaitility.core.ConditionFactory#timeoutMessage",
        change: TextChange {
            old_name: "timeoutMessage",
            new_name: "describeTimeout",
            added: Some(Added {
                java_parameter: "boolean always",
                kotlin_parameter: "always: Boolean",
                argument: "false",
            }),
        },
        parameters: 1,
        maven: &["-Pkotlin", "-pl", "!:awaitility-groovy,!:awaitility-scala"],
    },
    Scenario {
        project: "logbook",
        target: "org.zalando.logbook.HttpRequest#withBody",
        change: TextChange {
            old_name: "withBody",
            new_name: "withBuffering",
            added: Some(Added {
                java_parameter: "int limit",
                kotlin_parameter: "limit: Int",
                argument: "0",
            }),
        },
        parameters: 0,
        maven: &[],
    },
    Scenario {
        project: "jdbi",
        target: "org.jdbi.v3.core.spi.JdbiPlugin#customizeJdbi",
        change: TextChange {
            old_name: "customizeJdbi",
            new_name: "setUpJdbi",
            added: None,
        },
        parameters: 1,
        maven: &[],
    },
];

impl Scenario {
    /// The whole script one `vlie_eval` call runs.
    pub fn script(&self) -> String {
        let mut script = format!(
            "tx.change_signature('{}', name='{}'",
            self.target, self.change.new_name
        );
        if let Some(added) = &self.change.added {
            let kept = (0..self.parameters).map(|index| format!("'#{index}'"));
            let added = format!("'{} = {}'", added.java_parameter, added.argument);
            let parameters: Vec<String> = kept.chain([added]).collect();
            script += &format!(", parameters=[{}]", parameters.join(", "));
        }
        script + ")"
    }
}

/// What one way of making the change cost, and what it left.
#[derive(Default)]
pub struct Outcome {
    pub calls: usize,
    pub sent: usize,
    pub received: usize,
    pub seconds: f64,
    pub changed: BTreeSet<PathBuf>,
    pub errors: BTreeSet<String>,
}

/// Source texts by their path in a project.
pub type Sources = BTreeMap<PathBuf, String>;

/// The scenarios a run measures: all, or the one `project` names.
pub fn selected(project: Option<&str>) -> Result<Vec<&'static Scenario>> {
    let selected: Vec<&Scenario> = SCENARIOS
        .iter()
        .filter(|s| project.is_none_or(|name| name == s.project))
        .collect();
    ensure!(!selected.is_empty(), "no scenario for that project");
    Ok(selected)
}

pub(super) fn run(args: &ApiChangeArgs) -> Result<()> {
    let root = workspace_root()?;
    let (vlie, profile) = benchmark_binary(&root)?;
    let selected = selected(args.project.as_deref())?;
    let conditions = Conditions::current(profile, None, true);
    writeln!(std::io::stdout(), "{}\n", conditions.describe()).expect("failed printing to stdout");
    let mut projects = Vec::new();
    for scenario in selected {
        projects.push(measure(&root, &vlie, scenario)?);
    }
    let record = Record {
        kind: "api-change".to_owned(),
        label: args.label.clone(),
        gated: false,
        conditions,
        projects,
    };
    writeln!(std::io::stdout(), "saved {}", record.save(&root)?.display())
        .expect("failed printing to stdout");
    Ok(())
}

fn measure(root: &Path, vlie: &Path, scenario: &Scenario) -> Result<ProjectRecord> {
    let checkout = root
        .join("tests/.cache/check-corpus")
        .join(scenario.project);
    ensure!(
        checkout.is_dir(),
        "{} is not downloaded; run `vlie-corpus check-corpus --project {} --prepare`",
        scenario.project,
        scenario.project
    );
    // Below the checkout, the copy builds with the Maven and the JDK that
    // `mise.toml` pins.
    let scratch = root.join("target/bench");
    fs::create_dir_all(&scratch).with_context(|| format!("creating {}", scratch.display()))?;
    let work = tempfile::tempdir_in(&scratch).context("creating the working copy")?;
    let project = Project {
        root: work.path().join(scenario.project),
        config: work.path().join("config"),
        cache: work.path().join("cache"),
        vlie,
        scenario,
    };
    copy(&checkout, &project.root)?;
    let original = project.sources()?;

    writeln!(
        std::io::stderr(),
        "{}: compiling before the change",
        scenario.project
    )
    .expect("failed printing to stderr");
    let before = project.compile()?;
    ensure!(
        before.is_empty(),
        "{} doesn't compile before the change:\n{}",
        scenario.project,
        listed(&before)
    );
    writeln!(
        std::io::stderr(),
        "{}: syncing the build model",
        scenario.project
    )
    .expect("failed printing to stderr");
    project.vlie(["trust", "--grant"])?;
    project.vlie(["sync"])?;

    writeln!(std::io::stderr(), "{}: one transaction", scenario.project)
        .expect("failed printing to stderr");
    let mut transaction = project.transaction(&original)?;
    let verified = project.sources()?;
    transaction.errors = project.compile()?;

    project.write(&original, &verified)?;
    writeln!(std::io::stderr(), "{}: text edits", scenario.project)
        .expect("failed printing to stderr");
    let mut text = project.text_edits(&original)?;
    let edited = project.sources()?;
    text.errors = project.compile()?;

    let (report, figures) = comparison(scenario, &transaction, &text, &verified, &edited);
    write!(std::io::stdout(), "{report}").expect("failed printing to stdout");
    ensure!(
        transaction.errors.is_empty(),
        "javac or kotlinc rejects the committed transaction in {}",
        scenario.project
    );
    Ok(ProjectRecord {
        language: None,
        invalid_reason: None,
        name: scenario.project.to_owned(),
        figures,
    })
}

/// The table that compares the transaction with the text edits, then the
/// compiler errors each left, and the same values as figures. `verified` and
/// `edited` are the sources each way left.
pub fn comparison(
    scenario: &Scenario,
    transaction: &Outcome,
    text: &Outcome,
    verified: &Sources,
    edited: &Sources,
) -> (String, Vec<Figure>) {
    let differing = changed(verified, edited).len();
    let (missed, excess) = (
        transaction.changed.difference(&text.changed).count(),
        text.changed.difference(&transaction.changed).count(),
    );
    let mut out = format!("{}: `{}`\n", scenario.project, scenario.script());
    out.push_str("| Measure | Transaction | Text edits |\n| :--- | ---: | ---: |\n");
    let mut figures = Vec::new();
    let mut row = |name: &str, unit: Unit, values: [f64; 2]| {
        let digits = usize::from(unit == Unit::Seconds) * 2;
        let _ = writeln!(
            out,
            "| {name} | {:.digits$} | {:.digits$} |",
            values[0], values[1]
        );
        for (side, value) in ["transaction", "text"].into_iter().zip(values) {
            figures.push(Figure::new(format!("{side}: {name}"), unit, vec![value]));
        }
    };
    let both = |count: fn(&Outcome) -> usize| [transaction, text].map(|o| count(o) as f64);
    row("compiler errors", Unit::Count, both(|o| o.errors.len()));
    row("tool calls", Unit::Count, both(|o| o.calls));
    row("bytes sent", Unit::Count, both(|o| o.sent));
    row("bytes received", Unit::Count, both(|o| o.received));
    row("files changed", Unit::Count, both(|o| o.changed.len()));
    row("files missed", Unit::Count, [0.0, missed as f64]);
    row("unrelated files changed", Unit::Count, [0.0, excess as f64]);
    row(
        "files that differ from the verified result",
        Unit::Count,
        [0.0, differing as f64],
    );
    row(
        "edit time in seconds",
        Unit::Seconds,
        [transaction.seconds, text.seconds],
    );
    for (side, outcome) in [("transaction", transaction), ("text edits", text)] {
        if !outcome.errors.is_empty() {
            let _ = writeln!(out, "\nafter the {side}:\n{}", listed(&outcome.errors));
        }
    }
    out.push('\n');
    (out, figures)
}

/// Every file the text edits of `change` rewrite in `original`, with its new
/// text, and what an agent pays for them.
pub fn text_pass(original: &Sources, scenario: &Scenario) -> (Outcome, Sources) {
    let change = &scenario.change;
    let mut outcome = Outcome {
        calls: 1,
        sent: change.old_name.len(),
        ..Outcome::default()
    };
    let mut edits = Sources::new();
    for (path, source) in original {
        let kotlin = path.extension() == Some(OsStr::new("kt"));
        let Some(edited) = text::edit(source, kotlin, change) else {
            continue;
        };
        let shown = path.as_os_str().len();
        // The search answers with a line per match, the read with the
        // file, and an edit sends each changed line, old and new.
        let found = text::matching_lines(source, change.old_name);
        outcome.received += found.map(|line| shown + line.len() + 2).sum::<usize>();
        outcome.received += source.len();
        outcome.calls += 2;
        outcome.sent += shown * 2;
        outcome.sent += source
            .lines()
            .zip(edited.lines())
            .filter(|(old, new)| old != new)
            .map(|(old, new)| old.len() + new.len())
            .sum::<usize>();
        outcome.changed.insert(path.clone());
        edits.insert(path.clone(), edited);
    }
    (outcome, edits)
}

/// Whether the answer of `vlie eval` says the transaction in `project` was
/// committed. `stderr` explains an answer that isn't JSON.
pub fn check_committed(stdout: &[u8], stderr: &str, project: &str) -> Result<()> {
    let answer: Value = serde_json::from_slice(stdout)
        .with_context(|| format!("vlie eval gave no answer: {stderr}"))?;
    ensure!(
        answer["tx"]["status"] == "committed",
        "the transaction in {project} was not committed: {answer}"
    );
    Ok(())
}

/// The compiler errors of a build that ended with `success` and printed `log`.
/// A failed build with none tells nothing about the sources.
pub fn build_errors(success: bool, log: &str, root: &Path) -> Result<BTreeSet<String>> {
    let errors = compiler_errors(log, root);
    if !success && errors.is_empty() {
        bail!("the build failed without a compiler error:\n{}", tail(log));
    }
    Ok(errors)
}

/// A working copy of one project.
struct Project<'a> {
    root: PathBuf,
    /// The configuration that trusts the copy, apart from the user's own.
    config: PathBuf,
    /// The evaluation's own cache, empty when it starts.
    cache: PathBuf,
    vlie: &'a Path,
    scenario: &'a Scenario,
}

impl Project<'_> {
    fn vlie_command(&self) -> Command {
        let mut command = Command::new(self.vlie);
        command
            .current_dir(&self.root)
            .env("XDG_CONFIG_HOME", &self.config)
            .env("VLIE_NO_DAEMON", "1")
            .env("MAVEN_ARGS", self.scenario.maven.join(" "))
            .stdin(Stdio::null());
        command
    }

    fn vlie<const N: usize>(&self, arguments: [&str; N]) -> Result<()> {
        succeed(self.vlie_command().args(arguments))?;
        Ok(())
    }

    /// Makes the change with one committing evaluation, the one `vlie_eval`
    /// runs, which writes nothing unless the result has no new error.
    fn transaction(&self, original: &Sources) -> Result<Outcome> {
        let script = self.scenario.script();
        let started = Instant::now();
        let output = self
            .vlie_command()
            .args(["eval", "--mode", "commit", "--verify", "no_new_errors"])
            .args(["--allow-dirty", "--no-sync", "--format", "json", &script])
            .env("XDG_CACHE_HOME", &self.cache)
            .output()
            .context("starting vlie")?;
        let seconds = started.elapsed().as_secs_f64();
        check_committed(&output.stdout, &stderr(&output), self.scenario.project)?;
        Ok(Outcome {
            calls: 1,
            sent: script.len(),
            received: output.stdout.len(),
            seconds,
            changed: changed(original, &self.sources()?),
            errors: BTreeSet::new(),
        })
    }

    /// Makes the change by its text: one search, then one read and one edit
    /// of each file with a match.
    fn text_edits(&self, original: &Sources) -> Result<Outcome> {
        let started = Instant::now();
        let (mut outcome, edits) = text_pass(original, self.scenario);
        for (path, edited) in edits {
            fs::write(self.root.join(&path), edited)
                .with_context(|| format!("writing {}", path.display()))?;
        }
        outcome.seconds = started.elapsed().as_secs_f64();
        Ok(outcome)
    }

    /// The distinct errors javac and kotlinc report for main and test
    /// sources. A module whose dependency failed isn't compiled, so the count
    /// is a lower bound for a project that has errors.
    fn compile(&self) -> Result<BTreeSet<String>> {
        let output = Command::new("mvn")
            .current_dir(&self.root)
            // `clean`, because an earlier build's classes would hide a source
            // that no longer compiles.
            .args(["-B", "-ntp", "-fae", "clean", "test-compile"])
            .args(["-DskipTests", "-Dcheckstyle.skip", "-Denforcer.skip"])
            .args(self.scenario.maven)
            .stdin(Stdio::null())
            .output()
            .context("starting mvn")?;
        let log = String::from_utf8_lossy(&output.stdout);
        build_errors(output.status.success(), &log, &self.root)
    }

    /// Every Java and Kotlin source by its path in the project.
    fn sources(&self) -> Result<Sources> {
        let mut sources = Sources::new();
        let entries = WalkDir::new(&self.root).into_iter();
        for entry in entries.filter_entry(|entry| !is_output(entry.file_name())) {
            let entry = entry?;
            let extension = entry.path().extension().and_then(OsStr::to_str);
            if !matches!(extension, Some("java" | "kt")) {
                continue;
            }
            let text = fs::read_to_string(entry.path())
                .with_context(|| format!("reading {}", entry.path().display()))?;
            let path = entry.path().strip_prefix(&self.root)?.to_path_buf();
            sources.insert(path, text);
        }
        Ok(sources)
    }

    /// Writes the files of `wanted` that `present` has with other text.
    fn write(&self, wanted: &Sources, present: &Sources) -> Result<()> {
        for path in changed(wanted, present) {
            fs::write(self.root.join(&path), &wanted[&path])
                .with_context(|| format!("restoring {}", path.display()))?;
        }
        Ok(())
    }
}

/// The files whose text differs between `before` and `after`.
pub fn changed(before: &Sources, after: &Sources) -> BTreeSet<PathBuf> {
    before
        .iter()
        .filter(|(path, text)| after.get(*path) != Some(*text))
        .map(|(path, _)| path.clone())
        .collect()
}

/// Whether a directory holds build output or metadata and no source.
pub fn is_output(name: &OsStr) -> bool {
    name == "target" || name == ".git" || name == ".vlie"
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let entries = WalkDir::new(from).into_iter();
    for entry in entries.filter_entry(|entry| !is_output(entry.file_name())) {
        let entry = entry?;
        let target = to.join(entry.path().strip_prefix(from)?);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            fs::copy(entry.path(), &target)
                .with_context(|| format!("copying {}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// The error lines that name a Java or Kotlin file, once each.
pub fn compiler_errors(log: &str, root: &Path) -> BTreeSet<String> {
    let root = format!("{}/", root.display());
    log.lines()
        .filter_map(|line| line.strip_prefix("[ERROR] "))
        .map(|line| line.trim_start_matches("file://").replace(&root, ""))
        .filter(|line| [".java:", ".kt:"].iter().any(|kind| line.contains(kind)))
        .collect()
}

/// Up to ten of `errors`, a line each.
pub fn listed(errors: &BTreeSet<String>) -> String {
    let mut lines: Vec<&str> = errors.iter().take(10).map(String::as_str).collect();
    let more = errors.len() - lines.len();
    let more = format!("and {more} more");
    if errors.len() > lines.len() {
        lines.push(&more);
    }
    lines.join("\n")
}

fn tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    lines[lines.len().saturating_sub(30)..].join("\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn succeed(command: &mut Command) -> Result<Output> {
    let output = command
        .output()
        .with_context(|| format!("starting {command:?}"))?;
    ensure!(
        output.status.success(),
        "{command:?} failed: {}",
        stderr(&output)
    );
    Ok(output)
}
