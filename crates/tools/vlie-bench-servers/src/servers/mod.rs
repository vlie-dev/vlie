// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench servers`: Vlie beside other Java language servers, on
//! the same projects, through the same client, with every answer checked
//! against javac (ADR-0486, ADR-0487, ADR-0488, SPC-0831).

mod catalog;
mod milestones;
mod record;
mod scenarios;
mod session;

use std::io::Write as _;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Args;

use self::record::{
    ComparisonConditions, ComparisonRecord, ProjectResult, ScenarioResult, ServerConditions,
    ServerResult,
};
use self::session::{Session, seconds};
use vlie_bench_harness::facts::positions::{Category, Site};
use vlie_bench_harness::facts::{self, Facts};
use vlie_bench_harness::install;
use vlie_bench_harness::judge;
use vlie_bench_harness::outcome::{self, Outcome};
use vlie_bench_harness::record::{Conditions, Unit, workspace_root};
use vlie_bench_harness::servers::{self, Description, Import, LaunchContext};

/// The five projects the comparison measures by default, each with only Java
/// sources in its modules and no native module (REQ-3979).
const PROJECTS: &[&str] = &["jackson-databind", "rxjava", "spoon", "guava", "checkstyle"];

/// The collector every JVM-hosted server runs with (REQ-3940).
const COLLECTOR: &str = "-XX:+UseG1GC";

/// Arguments for `cargo xtask bench servers`.
#[derive(Args)]
pub struct ServersArgs {
    /// The servers to measure, by description id; default every one.
    #[arg(long, value_delimiter = ',')]
    server: Vec<String>,
    /// Measure one corpus project in place of the default five.
    #[arg(long)]
    project: Option<String>,
    /// The scenario groups to run, `A` to `Q`; default all.
    #[arg(long, value_delimiter = ',', value_parser = group)]
    group: Vec<char>,
    /// Runs per project and server.
    #[arg(long, default_value = "3")]
    runs: NonZeroUsize,
    /// Rounds of each per-request scenario in a session; the first is
    /// reported apart and kept out of the warm figure.
    #[arg(long, default_value = "3")]
    rounds: NonZeroUsize,
    /// Positions each per-request scenario asks at in one round.
    #[arg(long, default_value = "20")]
    positions: NonZeroUsize,
    /// The maximum heap of every JVM-hosted server at once.
    #[arg(long, default_value = "8g")]
    heap: String,
    /// Minutes a startup milestone may take before it counts as `timeout`,
    /// at most a week.
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..=10_080))]
    milestone_timeout: u64,
    /// The unresolved-symbol errors javac may report before a project's
    /// facts are refused.
    #[arg(long, default_value_t = 0)]
    max_unresolved: usize,
    /// The corpus directory, when it isn't this checkout's.
    #[arg(long)]
    corpus: Option<PathBuf>,
    /// The name the record is saved under.
    #[arg(long, default_value = "servers", value_parser = file_label)]
    label: String,
    /// Remove installations no description pins, then exit.
    #[arg(long)]
    prune: bool,
}

/// A scenario group's letter, in either case.
fn group(text: &str) -> Result<char, String> {
    let mut letters = text.chars().map(|c| c.to_ascii_uppercase());
    match (letters.next(), letters.next()) {
        (Some(letter), None) if catalog::CATALOG.iter().any(|s| s.group() == letter) => Ok(letter),
        _ => Err("the scenario groups are `A` to `Q`".to_string()),
    }
}

/// A label the record's file can be named with, checked before a run of
/// hours has something to save.
fn file_label(text: &str) -> Result<String, String> {
    if text.is_empty() || text.contains(['/', '\\']) || text.contains("..") {
        return Err("a label is a part of a file name".to_string());
    }
    Ok(text.to_string())
}

/// The descriptions `ids` name, or every one when it names none. An id no
/// description has is an error: a run without the server it was asked for
/// compares nothing with it.
fn choose<'a>(all: &'a [Description], ids: &[String]) -> Result<Vec<&'a Description>> {
    let known = |id: &&String| all.iter().any(|d| d.id == **id);
    if let Some(unknown) = ids.iter().find(|id| !known(id)) {
        let known: Vec<&str> = all.iter().map(|d| d.id.as_str()).collect();
        bail!(
            "no server description is named `{unknown}`; there are {}",
            known.join(", ")
        );
    }
    Ok(all
        .iter()
        .filter(|d| ids.is_empty() || ids.contains(&d.id))
        .collect())
}

/// What every session of one comparison shares.
#[derive(Clone, Default)]
pub(crate) struct Plan {
    pub rounds: usize,
    pub positions: usize,
    pub groups: Vec<char>,
    runs: usize,
    jdk: PathBuf,
    heap: String,
}

impl Plan {
    pub(crate) fn runs_group(&self, group: char) -> bool {
        self.groups.is_empty() || self.groups.contains(&group)
    }
}

/// Runs the multi-server LSP comparison suite.
pub fn run(args: &ServersArgs) -> Result<()> {
    session::set_milestone_timeout(std::time::Duration::from_secs(args.milestone_timeout * 60));
    let root = workspace_root()?;
    let all = servers::load_all(&servers::servers_dir(&root))?;
    if args.prune {
        let freed = install::prune(&all)?;
        let _ = writeln!(
            std::io::stdout(),
            "removed {:.0} MB of unpinned installations",
            freed as f64 / 1e6
        );
        return Ok(());
    }
    let chosen = choose(&all, &args.server)?;
    // What was asked for and couldn't be measured: the run goes on with the
    // rest, records it and fails at the end.
    let mut skipped = Vec::new();
    let mut skip = |reason: String| {
        let _ = writeln!(std::io::stderr(), "skipping {reason}");
        skipped.push(reason);
    };
    // Installation runs before any clock and counts toward no figure
    // (REQ-3971 to REQ-3974).
    let jdk = install::ensure_jdk()?;
    let mut installed = Vec::new();
    for desc in &chosen {
        match install::ensure(desc, &root, Some(&jdk)) {
            Ok(dir) => installed.push((*desc, dir)),
            Err(e) => skip(format!("{}: {e:#}", desc.id)),
        }
    }
    if installed.is_empty() {
        bail!("no server could be installed");
    }
    if let Some(notice) = install::size_notice() {
        let _ = writeln!(std::io::stderr(), "{notice}");
    }
    let corpus = args
        .corpus
        .clone()
        .unwrap_or_else(|| root.join("tests/.cache/check-corpus"));
    let names: Vec<String> = match &args.project {
        Some(name) => vec![name.clone()],
        None => PROJECTS.iter().map(|p| (*p).to_string()).collect(),
    };
    let plan = Plan {
        rounds: args.rounds.get(),
        positions: args.positions.get(),
        groups: args.group.clone(),
        runs: args.runs.get(),
        jdk: jdk.clone(),
        heap: args.heap.clone(),
    };
    let work = root.join("target/bench/servers");
    let mut projects = Vec::new();
    for name in &names {
        let dir = corpus.join(name);
        if !dir.is_dir() {
            skip(format!("{name}: {} isn't there", dir.display()));
            continue;
        }
        // The project's own build runs once, untimed, before javac's facts
        // and before any server, so no session downloads a dependency or
        // generates a source inside a measurement.
        if let Err(e) = prepare_build(&dir, &work.join("prepared").join(name)) {
            let _ = writeln!(
                std::io::stderr(),
                "  {name}: the build tool's preparation failed: {e:#}"
            );
        }
        let facts = match facts::derive(&dir, &jdk, args.max_unresolved) {
            Ok(facts) => facts,
            Err(e) => {
                skip(format!("{name}: {e:#}"));
                continue;
            }
        };
        let summary = facts.summary();
        let _ = writeln!(
            std::io::stderr(),
            "facts for {name}: {} files, {} javac errors, {} unresolved symbols",
            summary.files,
            summary.errors,
            summary.unresolved
        );
        let mut servers = Vec::new();
        for (desc, dir_installed) in &installed {
            let _ = writeln!(std::io::stderr(), "measuring {} on {name}...", desc.id);
            let result = measure(
                desc,
                dir_installed,
                &plan,
                &dir,
                &facts,
                &work.join(format!("{}-{name}", desc.id)),
            );
            match result {
                Ok(result) => servers.push(result),
                Err(e) => skip(format!("{} on {name}: {e:#}", desc.id)),
            }
        }
        if !servers.is_empty() {
            projects.push(ProjectResult {
                project: name.clone(),
                servers,
            });
        }
    }
    if projects.is_empty() {
        bail!("no project could be measured under {}", corpus.display());
    }
    let record = ComparisonRecord {
        label: args.label.clone(),
        conditions: Conditions::current("dist", None, true),
        comparison: ComparisonConditions {
            jdk: install::jdk_release()?,
            heap: args.heap.clone(),
            collector: COLLECTOR.to_string(),
            page_cache: "warmed before every session: project, installation, JDK".to_string(),
            network: "the servers' offline settings after one untimed import".to_string(),
            position_rule: format!(
                "{} Count per scenario and round: {}.",
                facts::positions::rule_description(),
                plan.positions
            ),
            runs: plan.runs,
        },
        servers: installed
            .iter()
            .map(|(d, _)| ServerConditions {
                id: d.id.clone(),
                name: d.name.clone(),
                version: d.version.clone(),
                settings: serde_json::json!({
                    "initializationOptions": d.settings.initialization_options,
                    "configuration": d.settings.configuration,
                }),
                import: match d.import {
                    Import::SelfImport => "self",
                    Import::Model { .. } => "model",
                }
                .to_string(),
                persisted_state: if d.state.persists {
                    "keeps state between sessions, deleted before each cold run"
                } else {
                    "keeps nothing between sessions"
                }
                .to_string(),
            })
            .collect(),
        projects,
        skipped,
    };
    let _ = write!(std::io::stdout(), "{}", record.report());
    let path = record.save(&root)?;
    let _ = writeln!(std::io::stdout());
    let _ = writeln!(std::io::stdout(), "saved {}", path.display());
    if !record.skipped.is_empty() {
        bail!("not measured: {}", record.skipped.join("; "));
    }
    Ok(())
}

/// Every run of one server on one project, or why none can start: the
/// project can't be copied, or the server's earlier state can't be deleted.
fn measure(
    desc: &Description,
    installed: &Path,
    plan: &Plan,
    project: &Path,
    facts: &Facts,
    work: &Path,
) -> Result<ServerResult> {
    let mut results: Vec<ScenarioResult> = Vec::new();
    let clone = work.join("project");
    let ctx = LaunchContext {
        install: installed.to_path_buf(),
        jdk: desc.jvm.then(|| plan.jdk.clone()),
        heap: plan.heap.clone(),
        collector: COLLECTOR.to_string(),
        state: work.join("state"),
        project: clone.clone(),
        port: None,
    };
    let logs = work.join("logs");
    std::fs::create_dir_all(&logs).with_context(|| format!("creating {}", logs.display()))?;
    scratch_clone(project, &clone).with_context(|| format!("copying {}", project.display()))?;
    // A `model` server's model is prepared once, in the clone, so it names
    // the clone's files, and outside every session: its time is its own
    // figure, A7, and part of no milestone (REQ-3939). Every run reuses the
    // prepared clone, and the scenarios restore what they edit.
    if let Some(mut command) = desc.import_command(&ctx) {
        let started = Instant::now();
        let output = command.stdout(std::process::Stdio::null()).output();
        let took = seconds(Instant::now(), started);
        let entry = once(
            "A7",
            "model preparation before the run, read by the server after",
            "cold",
        );
        if let Ok(o) = &output {
            let _ = std::fs::write(logs.join("import.log"), &o.stderr);
        }
        match output {
            Ok(o) if o.status.success() => {
                results.push(entry.passed(took));
                // The seconds the command spent in a Maven build phase, apart
                // from the rest of its preparation (REQ-3983).
                if let Some(phase) = build_phase_seconds(&String::from_utf8_lossy(&o.stderr)) {
                    results
                        .push(once("A7", "of which the Maven build phase", "cold").passed(phase));
                }
            }
            failed => {
                let why = match failed {
                    Ok(o) => o.status.to_string(),
                    Err(e) => e.to_string(),
                };
                let _ = writeln!(
                    std::io::stderr(),
                    "  {}: preparing the model failed: {why}",
                    desc.id
                );
                results.push(entry.failed(Outcome::Error));
            }
        }
    }
    // The sessions work on the clone, so the facts' paths resolve there.
    let rebased = facts.rebased(&clone);
    // One untimed session fills the build tools' and the server's caches
    // before any timed run, and its results are dropped. It starts from no
    // server state at all, so state a killed earlier run left can't reach
    // the runs it primes.
    clear_state(desc, &ctx)?;
    let priming = Plan {
        groups: vec!['B'],
        ..plan.clone()
    };
    let _ = session_run(
        desc,
        &ctx,
        &rebased,
        &priming,
        &logs.join("priming.log"),
        "cold",
        false,
    );
    let warmed = desc.installed_files(installed);
    let mut imported = true;
    for run in 0..plan.runs {
        // Cold: everything warm but the server's own caches, which are
        // deleted (REQ-3935); the page cache holds the project, the
        // installation and the JDK, read just before (REQ-3936). A run that
        // starts from state it couldn't delete isn't cold, so it is none.
        if let Err(e) = clear_state(desc, &ctx) {
            let _ = writeln!(std::io::stderr(), "  {}: {e:#}", desc.id);
            let entry = once("B1", "initialize answer", "cold").failed(Outcome::Error);
            merge(&mut results, vec![entry], run);
            imported = false;
            continue;
        }
        warm_page_cache(&[&clone, &warmed, &plan.jdk]);
        let stderr = logs.join(format!("run{run}-cold.log"));
        let cold = session_run(desc, &ctx, &rebased, plan, &stderr, "cold", true);
        imported &= cold.1;
        merge(&mut results, cold.0, run);
        if desc.state.persists {
            // Warm: the same, with the server's own caches as the cold
            // session left them (REQ-3937 for a server that keeps none: its
            // warm figures are the later rounds).
            warm_page_cache(&[&clone, &warmed, &plan.jdk]);
            let stderr = logs.join(format!("run{run}-warm.log"));
            let warm = session_run(desc, &ctx, &rebased, plan, &stderr, "warm", false);
            merge(&mut results, warm.0, run);
        }
        // A3's other first files each need a cold start, so they run last,
        // after the warm session has used the state the cold one left.
        if plan.runs_group('A') {
            let mut kinds = Vec::new();
            for (kind, site) in first_file_kinds(&rebased) {
                let file = kind.replace(' ', "-");
                let stderr = logs.join(format!("run{run}-first-{file}.log"));
                warm_page_cache(&[&clone, &warmed, &plan.jdk]);
                first_file_session(desc, &ctx, &rebased, &stderr, &site, kind, &mut kinds);
            }
            merge(&mut results, kinds, run);
        }
    }
    start_from_no_model(&mut results, desc.import_command(&ctx).is_some());
    Ok(ServerResult {
        server: desc.id.clone(),
        imported,
        scenarios: results,
    })
}

/// Delete everything the server keeps between two sessions, so the next one
/// starts cold (REQ-3935).
fn clear_state(desc: &Description, ctx: &LaunchContext) -> Result<()> {
    for path in desc.state_paths(ctx) {
        let removed = match std::fs::symlink_metadata(&path) {
            Ok(found) if found.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
        removed.with_context(|| format!("deleting the server's state {}", path.display()))?;
    }
    Ok(())
}

/// The seconds of the Maven build phase a `vlie sync` reported on standard
/// error: `Maven build phase: ran test-compile, 8.7 s` is 8.7 and
/// `Maven build phase: skipped, ...` is 0. `None` where it reported neither.
fn build_phase_seconds(stderr: &str) -> Option<f64> {
    stderr.lines().find_map(|line| {
        let phase = line.strip_prefix("Maven build phase: ")?;
        if phase.starts_with("skipped") {
            return Some(0.0);
        }
        let (_, rest) = phase.strip_prefix("ran ")?.split_once(", ")?;
        rest.strip_suffix(" s")?.parse().ok()
    })
}

/// A8: each cold milestone of a project with no model yet. A server that
/// reads a model prepared before the run needs it first, so A7 is added to
/// each of its cold milestones; one that imports the build inside its
/// startup already has the import in them, so its figures are repeated
/// unchanged. Both then answer the same question, how long from nothing to
/// each milestone, which B alone doesn't for a server whose preparation is
/// timed apart (REQ-3939). A model server whose preparation failed gets no
/// A8, since the sum is unknown.
fn start_from_no_model(results: &mut Vec<ScenarioResult>, reads_a_model: bool) {
    let prepared = results
        .iter()
        .find(|r| r.id == "A7")
        .and_then(|r| r.runs.iter().flatten().next().copied());
    if reads_a_model && prepared.is_none() {
        return;
    }
    let added = if reads_a_model {
        prepared.unwrap_or_default()
    } else {
        0.0
    };
    let totals: Vec<ScenarioResult> = results
        .iter()
        .filter(|r| matches!(r.id.as_str(), "B2" | "B3" | "B4" | "B5" | "B6"))
        .filter_map(|r| {
            let milestone = r.figure.strip_suffix(" (cold)")?;
            Some(ScenarioResult {
                id: "A8".to_string(),
                figure: format!("{milestone}, from no model (cold)"),
                start: if reads_a_model {
                    "import start"
                } else {
                    "process spawn"
                }
                .to_string(),
                stop: r.stop.clone(),
                unit: Unit::Seconds,
                kind: record::Kind::PerRun,
                runs: r
                    .runs
                    .iter()
                    .map(|run| run.iter().map(|v| v + added).collect())
                    .collect(),
                first_round: Vec::new(),
                outcomes: r.outcomes.clone(),
            })
        })
        .collect();
    results.extend(totals);
}

/// One session: spawn, milestones, and with `scenarios` the catalog's other
/// groups. Returns its results and whether the server reached the semantic
/// milestone, which says it imported the build.
fn session_run(
    desc: &Description,
    ctx: &LaunchContext,
    facts: &Facts,
    plan: &Plan,
    stderr: &Path,
    state: &'static str,
    scenarios: bool,
) -> (Vec<ScenarioResult>, bool) {
    let not_started = |outcome| {
        let entry = once("B1", "initialize answer", state).failed(outcome);
        (vec![entry], false)
    };
    let size_before = state_size(desc, ctx);
    let Some(first) = facts.largest_file(5000) else {
        return not_started(Outcome::NoSite);
    };
    let planted = match milestones::plant(&first.file) {
        Ok(planted) => planted,
        Err(e) => {
            let _ = writeln!(
                std::io::stderr(),
                "  planting an error beside {}: {e}",
                first.file.display()
            );
            return not_started(Outcome::Error);
        }
    };
    let mut session = match Session::start(desc, ctx, facts, stderr, state) {
        Ok(session) => session,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "  {}: {e:#}", desc.id);
            let _ = std::fs::remove_file(&planted);
            return not_started(judge::failure(&e));
        }
    };
    milestones::run(&mut session, &first, &planted);
    let reached = |results: &[ScenarioResult]| {
        results
            .iter()
            .any(|r| r.id == "B3" && !r.runs.iter().all(Vec::is_empty))
    };
    if scenarios && plan.runs_group('A') {
        opened_after_indexed(&mut session, facts);
    }
    if scenarios {
        scenarios::run_all(&mut session, plan);
    }
    session.close_all_and_settle();
    let mut results = session.finish();
    // M3 needs a server that hasn't indexed yet, so it gets its own session,
    // started after this one ends, on the same clone and the state it left.
    if scenarios && plan.runs_group('M') {
        match scenarios::before_indexed(desc, ctx, facts, stderr) {
            Ok(m3) => results.extend(m3),
            Err(outcome) => {
                results.push(once("M3", "requests before indexed", "warm").failed(outcome));
            }
        }
    }
    // Q5 needs a client that declares no watched-file registration, so it
    // gets its own session too (REQ-3996).
    if scenarios && plan.runs_group('Q') {
        match scenarios::unwatched_discovery(desc, ctx, facts, stderr) {
            Ok(q5) => results.extend(q5),
            Err(outcome) => {
                let figure = "written file to symbol, no notification";
                results.push(once("Q5", figure, "warm").failed(outcome));
            }
        }
    }
    let size_after = state_size(desc, ctx);
    results.push(
        once("N4", "persisted-state size before spawn", state)
            .bytes()
            .passed(size_before as f64),
    );
    results.push(
        once("N4", "persisted-state size after exit", state)
            .bytes()
            .passed(size_after as f64),
    );
    let imported = reached(&results);
    let _ = std::fs::remove_file(&planted);
    (results, imported)
}

/// A5: a file opened after the server is indexed, timed from `didOpen` to
/// the first byte of its document symbols, when they pass.
fn opened_after_indexed(session: &mut Session<'_>, facts: &Facts) {
    const FIGURE: &str = "a file opened after indexed";
    let Some(site) = facts.smallest_class_file() else {
        return session.record_once_failed("A5", FIGURE, Outcome::NoSite);
    };
    let uri = session::file_uri(&site.file);
    let opened = std::fs::read_to_string(&site.file)
        .map_err(anyhow::Error::from)
        .and_then(|text| session.client.open(&uri, "java", &text));
    let opened = match opened {
        Ok(opened) => opened,
        Err(e) => return session.record_once_failed("A5", FIGURE, judge::failure(&e)),
    };
    let answer = session.request(
        "textDocument/documentSymbol",
        serde_json::json!({"textDocument": {"uri": uri}}),
    );
    match judge::judge_from(answer, opened, |a| {
        judge::satisfies("textDocument/documentSymbol", &site.expected, a)
    }) {
        (Outcome::Passed, Some(took)) => session.record_once("A5", FIGURE, took),
        (outcome, _) => session.record_once_failed("A5", FIGURE, outcome),
    }
}

/// The first-file kinds A3 starts with beside the largest file: the
/// smallest class, a test file and the file deepest in its module.
fn first_file_kinds(facts: &Facts) -> Vec<(&'static str, Site)> {
    let files = facts.positions(Category::SourceFile, usize::MAX);
    let mut kinds = Vec::new();
    if let Some(site) = facts.smallest_class_file() {
        kinds.push(("smallest class", site));
    }
    let relative = |s: &Site| {
        s.file
            .strip_prefix(facts.root())
            .unwrap_or(&s.file)
            .to_path_buf()
    };
    if let Some(site) = files
        .iter()
        .find(|s| relative(s).components().any(|c| c.as_os_str() == "test"))
    {
        kinds.push(("test file", site.clone()));
    }
    if let Some(site) = files
        .iter()
        .max_by_key(|s| relative(s).components().count())
    {
        kinds.push(("deepest file", site.clone()));
    }
    kinds
}

/// A3 for one more first-file kind: a cold session timed to that file's
/// first passing document symbols.
fn first_file_session(
    desc: &Description,
    ctx: &LaunchContext,
    facts: &Facts,
    stderr: &Path,
    site: &Site,
    kind: &str,
    results: &mut Vec<ScenarioResult>,
) {
    let figure = format!("first syntax answer, {kind}");
    let started =
        clear_state(desc, ctx).and_then(|()| Session::start(desc, ctx, facts, stderr, "cold"));
    let mut session = match started {
        Ok(session) => session,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "  {}: {e:#}", desc.id);
            results.push(once("A3", &figure, "cold").failed(judge::failure(&e)));
            return;
        }
    };
    let spawned = session.spawned;
    let reached = milestones::first_symbols(&mut session, site);
    session.finish();
    results.push(match reached {
        Ok(at) => once("A3", &figure, "cold").passed(seconds(at, spawned)),
        Err(outcome) => once("A3", &figure, "cold").failed(outcome),
    });
}

/// Fold one session's results into the server's, keeping each run's
/// samples apart under `run`.
fn merge(into: &mut Vec<ScenarioResult>, from: Vec<ScenarioResult>, run: usize) {
    for result in from {
        match into
            .iter_mut()
            .find(|r| r.id == result.id && r.figure == result.figure)
        {
            Some(existing) => {
                while existing.runs.len() <= run {
                    existing.runs.push(Vec::new());
                }
                existing.runs[run].extend(result.runs.into_iter().flatten());
                existing.first_round.extend(result.first_round);
                for (outcome, count) in result.outcomes.0 {
                    *existing.outcomes.0.entry(outcome).or_default() += count;
                }
            }
            None => {
                let mut result = result;
                let samples: Vec<f64> = result.runs.drain(..).flatten().collect();
                result.runs = vec![Vec::new(); run];
                result.runs.push(samples);
                into.push(result);
            }
        }
    }
}

/// A once-per-session result under construction.
struct Once(ScenarioResult);

fn once(id: &str, figure: &str, state: &str) -> Once {
    let spec = catalog::find(id);
    Once(ScenarioResult {
        id: id.to_string(),
        figure: format!("{figure} ({state})"),
        start: spec.map_or("", |s| s.start).to_string(),
        stop: spec.map_or("", |s| s.stop).to_string(),
        unit: Unit::Seconds,
        kind: record::Kind::PerRun,
        runs: vec![Vec::new()],
        first_round: Vec::new(),
        outcomes: outcome::Tally::default(),
    })
}

impl Once {
    fn bytes(mut self) -> Self {
        self.0.unit = Unit::Bytes;
        self
    }

    fn passed(mut self, value: f64) -> ScenarioResult {
        self.0.outcomes.add(Outcome::Passed);
        self.0.runs[0].push(value);
        self.0
    }

    fn failed(mut self, outcome: Outcome) -> ScenarioResult {
        self.0.outcomes.add(outcome);
        self.0
    }
}

/// The bytes the server's persisted state holds on disk (N4).
fn state_size(desc: &Description, ctx: &LaunchContext) -> u64 {
    desc.state_paths(ctx)
        .iter()
        .flat_map(|path| {
            walkdir::WalkDir::new(path)
                .into_iter()
                .filter_map(Result::ok)
        })
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

/// Copy `from` to `to`, replacing it, copy-on-write where the file system
/// offers it, so a run's edits never touch the corpus.
fn scratch_clone(from: &Path, to: &Path) -> Result<()> {
    if to.exists() {
        std::fs::remove_dir_all(to).with_context(|| format!("removing {}", to.display()))?;
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut command = Command::new("cp");
    if cfg!(target_os = "macos") {
        command.arg("-c");
    } else {
        command.arg("--reflink=auto");
    }
    let status = command.arg("-R").arg(from).arg(to).status()?;
    if !status.success() {
        bail!("cp exited with {status}");
    }
    Ok(())
}

/// What the marker of a prepared project holds. A marker with other text was
/// written by an older preparation, which built less, so the project is
/// prepared again (REQ-3982).
const PREPARED: &str = "prepared: main and test classes built\n";

/// Run `project`'s own build tool once, so its dependencies, its plugins,
/// its generated sources and its classes are on disk before javac's facts
/// and before any server imports it; a marker under `marker` skips a project
/// already prepared. Maven resolves everything the build needs offline and
/// compiles main and test classes; Gradle does the same, which resolves
/// their configurations and runs their annotation processors.
fn prepare_build(project: &Path, marker: &Path) -> Result<()> {
    if std::fs::read_to_string(marker).is_ok_and(|text| text == PREPARED) {
        return Ok(());
    }
    let mut command = if project.join("pom.xml").is_file() {
        let mut maven = Command::new("mvn");
        maven.args([
            "-B",
            "-q",
            "-DskipTests",
            "-Dmaven.javadoc.skip=true",
            "dependency:go-offline",
            "test-compile",
        ]);
        maven
    } else if project.join("gradlew").is_file() {
        let mut gradle = Command::new(project.join("gradlew"));
        gradle.args(["--quiet", "compileJava", "compileTestJava", "-x", "test"]);
        gradle
    } else {
        return Ok(());
    };
    let _ = writeln!(
        std::io::stderr(),
        "preparing {} with its build tool...",
        project.display()
    );
    let status = command
        .current_dir(project)
        .stdout(std::process::Stdio::null())
        .status()
        .context("running the project's build tool")?;
    if !status.success() {
        bail!("the build tool exited with {status}");
    }
    if let Some(parent) = marker.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(marker, PREPARED)?;
    Ok(())
}

/// Read every file under `roots` once, so the page cache holds them when a
/// session starts, cold or warm: what a run varies is the server's own
/// caches, and nothing else is read from disk inside a measurement.
fn warm_page_cache(roots: &[&Path]) {
    use std::io::Read as _;
    let mut buffer = vec![0; 1 << 20];
    for root in roots {
        for entry in walkdir::WalkDir::new(root)
            .into_iter()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            if let Ok(mut file) = std::fs::File::open(entry.path()) {
                while matches!(file.read(&mut buffer), Ok(n) if n > 0) {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: ServersArgs,
    }

    /// A value that measures nothing, or that fails once everything has been
    /// measured, is refused before anything runs.
    #[test]
    fn arguments_that_cannot_give_a_record_are_refused() {
        for bad in [
            ["--group", "Z"],
            ["--runs", "0"],
            ["--rounds", "0"],
            ["--positions", "0"],
            ["--milestone-timeout", "0"],
            ["--milestone-timeout", "18446744073709551615"],
            ["--label", ""],
            ["--label", "a/b"],
            ["--label", ".."],
        ] {
            assert!(
                Cli::try_parse_from(["bench", bad[0], bad[1]]).is_err(),
                "{bad:?}"
            );
        }
        let args = Cli::try_parse_from(["bench", "--group", "c,D", "--label", "x-1"]);
        assert_eq!(args.unwrap().args.group.len(), 2);
    }

    /// A run without a server it was asked for would pass for one that
    /// measured it.
    #[test]
    fn an_unknown_server_is_refused_beside_a_known_one() {
        let all = [servers::minimal_description()];
        let ids = |ids: &[&str]| -> Vec<String> { ids.iter().map(|i| (*i).to_string()).collect() };
        assert_eq!(choose(&all, &[]).unwrap().len(), 1);
        assert_eq!(choose(&all, &ids(&["example"])).unwrap().len(), 1);
        let error = choose(&all, &ids(&["example", "jdlts"])).unwrap_err();
        assert!(error.to_string().contains("jdlts"), "{error}");
    }

    /// REQ-3935: a cold run starts from no state, so state that is still
    /// there after the attempt to delete it is an error.
    #[test]
    fn state_is_deleted_or_the_run_is_not_cold() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = LaunchContext {
            install: dir.path().to_path_buf(),
            jdk: None,
            heap: String::new(),
            collector: String::new(),
            state: dir.path().join("state"),
            project: dir.path().join("project"),
            port: None,
        };
        let mut desc = servers::minimal_description();
        desc.state.paths = vec!["{state}".to_string(), "{project}/.example".to_string()];
        // Neither is there yet.
        clear_state(&desc, &ctx).unwrap();
        std::fs::create_dir_all(ctx.state.join("index")).unwrap();
        std::fs::create_dir(&ctx.project).unwrap();
        std::fs::write(ctx.project.join(".example"), "").unwrap();
        clear_state(&desc, &ctx).unwrap();
        assert!(!ctx.state.exists());
        assert!(!ctx.project.join(".example").exists());
        // A path that can't be looked at isn't known to be gone.
        std::fs::remove_dir(&ctx.project).unwrap();
        std::fs::write(&ctx.project, "").unwrap();
        let error = clear_state(&desc, &ctx).unwrap_err().to_string();
        assert!(error.contains(".example"), "{error}");
    }

    #[test]
    fn merging_keeps_each_runs_samples_apart() {
        let mut into = Vec::new();
        let first = once("B2", "first syntax answer", "cold").passed(1.0);
        merge(&mut into, vec![first], 0);
        let second = once("B2", "first syntax answer", "cold").passed(2.0);
        merge(&mut into, vec![second], 1);
        assert_eq!(into.len(), 1);
        assert_eq!(into[0].runs, vec![vec![1.0], vec![2.0]]);
        assert_eq!(into[0].outcomes.count(Outcome::Passed), 2);
    }

    fn cold_milestones() -> Vec<ScenarioResult> {
        let mut results = Vec::new();
        for (run, seconds) in [(0, 9.0), (1, 10.0)] {
            let semantic = once("B3", "first semantic answer", "cold").passed(seconds);
            let warm = once("B3", "first semantic answer", "warm").passed(1.0);
            merge(&mut results, vec![semantic, warm], run);
        }
        results
    }

    /// A server that reads a prepared model starts its clock at the
    /// preparation, so A7 is added to each cold milestone and no warm one.
    #[test]
    fn a_model_servers_cold_milestones_include_its_preparation() {
        let mut results = cold_milestones();
        results.push(once("A7", "model preparation", "cold").passed(20.0));
        start_from_no_model(&mut results, true);
        let totals: Vec<&ScenarioResult> = results.iter().filter(|r| r.id == "A8").collect();
        assert_eq!(totals.len(), 1);
        assert_eq!(
            totals[0].figure,
            "first semantic answer, from no model (cold)"
        );
        assert_eq!(totals[0].runs, vec![vec![29.0], vec![30.0]]);
        assert_eq!(totals[0].start, "import start");
        assert_eq!(totals[0].outcomes.count(Outcome::Passed), 2);
    }

    /// A server that imports inside its startup already has the import in
    /// its milestones, so they are repeated as they are.
    #[test]
    fn a_self_importing_servers_milestones_are_repeated_unchanged() {
        let mut results = cold_milestones();
        start_from_no_model(&mut results, false);
        let totals: Vec<&ScenarioResult> = results.iter().filter(|r| r.id == "A8").collect();
        assert_eq!(totals.len(), 1);
        assert_eq!(totals[0].runs, vec![vec![9.0], vec![10.0]]);
        assert_eq!(totals[0].start, "process spawn");
    }

    #[test]
    fn a_failed_preparation_leaves_no_total() {
        let mut results = cold_milestones();
        results.push(once("A7", "model preparation", "cold").failed(Outcome::Error));
        start_from_no_model(&mut results, true);
        assert!(results.iter().all(|r| r.id != "A8"));
    }

    #[test]
    fn the_build_phase_seconds_are_read_from_the_sync_line() {
        assert_eq!(
            build_phase_seconds(
                "Syncing project at /p...\nMaven build phase: ran test-compile, 8.7 s\n"
            ),
            Some(8.7)
        );
        assert_eq!(
            build_phase_seconds("Maven build phase: skipped, built since the last change"),
            Some(0.0)
        );
        assert_eq!(build_phase_seconds("Syncing project at /p...\n"), None);
    }

    #[test]
    fn a_scratch_clone_replaces_the_previous_one() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("A.java"), "class A {}").unwrap();
        let to = dir.path().join("work/to");
        scratch_clone(&from, &to).unwrap();
        std::fs::write(to.join("edited.java"), "x").unwrap();
        scratch_clone(&from, &to).unwrap();
        assert!(to.join("A.java").is_file());
        assert!(!to.join("edited.java").exists());
    }
}
