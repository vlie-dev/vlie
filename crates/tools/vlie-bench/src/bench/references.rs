// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exact-answer reference searches over generated Java, Kotlin and mixed projects.

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};

use vlie_bench_harness::lsp_client::Client;

use vlie_bench_harness::budgets::Budget;
use vlie_bench_harness::record::{Bound, Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_bench_harness::summary;
use vlie_bench_interactive::lsp::{file_uri, indexed_event, percentile, reply_to};

/// Allow cold indexing and semantic confirmation on heavily loaded hosts.
const TIMEOUT: Duration = Duration::from_secs(600);
/// Compact single-language projects for the scope and language comparison.
const SMALL_FILES: usize = 64;
/// The fixed mixed-project size used by the nightly cold-reference budget.
const REFERENCE_MIXED_FILES: usize = 2000;
/// The figure counting the requests the server interrupted.
pub const INTERRUPTED: &str = "interrupted requests";
/// Enough repeated requests to measure p50 and p95 without another cold scan.
const REPEATS: usize = 20;

#[derive(Args)]
pub(super) struct ReferencesArgs {
    /// Number of source files in the mixed project.
    #[arg(long, default_value_t = REFERENCE_MIXED_FILES)]
    mixed_files: usize,
    /// Label of the saved record.
    #[arg(long, default_value = "references")]
    label: String,
    /// Print the server's reference search phase counters and times.
    #[arg(long)]
    profile_search: bool,
    /// Enforce the reference latency budgets on the fixed projects, using
    /// the release binary.
    #[arg(long)]
    gate: bool,
    /// Check exact answers and interruption count without timing budgets.
    #[arg(long)]
    checks_only: bool,
}

#[derive(Copy, Clone)]
enum Project {
    Java,
    Kotlin,
    Mixed,
}

impl Project {
    fn name(self) -> &'static str {
        match self {
            Self::Java => "Java",
            Self::Kotlin => "Kotlin",
            Self::Mixed => "mixed",
        }
    }

    fn kotlin(self, file: usize) -> bool {
        match self {
            Self::Java => false,
            Self::Kotlin => true,
            Self::Mixed => file % 2 == 1,
        }
    }
}

struct Source {
    uri: String,
    text: String,
    language: &'static str,
}

impl Source {
    fn write(dir: &Path, name: &str, kotlin: bool, text: String) -> Result<Self> {
        let ext = if kotlin { "kt" } else { "java" };
        let path = dir.join(format!("{name}.{ext}"));
        fs::write(&path, &text)?;
        Ok(Self {
            uri: file_uri(&path),
            text,
            language: if kotlin { "kotlin" } else { "java" },
        })
    }

    fn location(&self, name: &str) -> Result<Value> {
        let offset = self
            .text
            .find(name)
            .context("generated source does not name the symbol")?;
        let prefix = &self.text[..offset];
        let line = prefix.bytes().filter(|&b| b == b'\n').count();
        let character = prefix.rsplit('\n').next().map_or(0, str::len);
        Ok(json!({"uri": self.uri, "range": {
            "start": {"line": line, "character": character},
            "end": {"line": line, "character": character + name.len()}
        }}))
    }
}

struct Fixture {
    declaration: Source,
    user: Source,
    other: Source,
    name: &'static str,
}

impl Fixture {
    fn generate(root: &Path, project: Project, files: usize, name: &'static str) -> Result<Self> {
        let dir = root.join("src/main/java");
        fs::create_dir_all(&dir)?;
        let kotlin = project.kotlin(0);
        let api = if kotlin {
            "package bench\nclass Api { fun value(): Int = 1; fun rareMarker(): Int = 2 }".into()
        } else {
            "package bench;\npublic class Api { public int value() { return 1; } public int rareMarker() { return 2; } int packageOnly() { return 3; } }".into()
        };
        let declaration = Source::write(&dir, "Api", kotlin, api)?;
        let caller = |class: &str, kotlin: bool| {
            let expr = format!("a.{name}()");
            if kotlin {
                format!("package bench\nclass {class} {{ fun call(a: Api): Int = {expr} }}")
            } else {
                format!("package bench;\nclass {class} {{ int call(Api a) {{ return {expr}; }} }}")
            }
        };
        let user = Source::write(
            &dir,
            "Caller",
            project.kotlin(1),
            caller("Caller", project.kotlin(1)),
        )?;
        let other = Source::write(
            &dir,
            "Other",
            project.kotlin(2),
            caller("Other", project.kotlin(2)),
        )?;
        for file in 3..files {
            let kotlin = project.kotlin(file);
            let class = format!("Noise{file}");
            // Every file spells the common name, but resolves it to a different owner.
            let text = if kotlin {
                format!(
                    "package bench.noise\nclass {class} {{ fun value(): Int = {file}; fun read(): Int = value() }}"
                )
            } else {
                format!(
                    "package bench.noise;\nclass {class} {{ int value() {{ return {file}; }} int read() {{ return value(); }} }}"
                )
            };
            Source::write(&dir, &class, kotlin, text)?;
        }
        Ok(Self {
            declaration,
            user,
            other,
            name,
        })
    }

    fn expected(&self) -> Result<Vec<Value>> {
        Ok(vec![
            self.declaration.location(self.name)?,
            self.user.location(self.name)?,
            self.other.location(self.name)?,
        ])
    }
}

struct Timing {
    started: Instant,
    first: f64,
    complete: f64,
    interruptions: usize,
}

fn request(
    client: &mut Client,
    fixture: &Fixture,
    token: usize,
    checks_only: bool,
) -> Result<Timing> {
    let deadline = Instant::now() + TIMEOUT;
    let mut started = None;
    let mut interruptions = 0;
    loop {
        let progress = format!("references-{token}-{interruptions}");
        let answer = client.request(
            "textDocument/references",
            json!({
                "textDocument": {"uri": fixture.declaration.uri},
                "position": fixture.declaration.location(fixture.name)?["range"]["start"],
                "context": {"includeDeclaration": true},
                "partialResultToken": progress
            }),
            deadline.saturating_duration_since(Instant::now()),
        )?;
        let start = *started.get_or_insert(answer.sent);
        let retry = matches!(&answer.result, Err(error) if error["code"] == -32801);
        if retry && Instant::now() < deadline {
            interruptions += 1;
            continue;
        }
        let result = answer
            .result
            .as_ref()
            .map_err(|error| anyhow::anyhow!("references: {error}"))?;
        let mut actual = result
            .as_array()
            .context("references did not return an array")?
            .clone();
        let mut first = if actual.is_empty() {
            None
        } else {
            Some(answer.first)
        };
        for event in client.notifications() {
            if event.value["method"] != "$/progress" || event.value["params"]["token"] != progress {
                continue;
            }
            ensure!(
                event.last <= answer.last,
                "reference batch arrived after the response"
            );
            let locations = event.value["params"]["value"]
                .as_array()
                .context("invalid reference batch")?;
            if !locations.is_empty() {
                first = Some(first.map_or(event.first, |at| at.min(event.first)));
                actual.extend(locations.iter().cloned());
            }
        }
        let expected = fixture.expected()?;
        ensure!(
            actual.len() == expected.len() && expected.iter().all(|loc| actual.contains(loc)),
            "{}: expected {expected:?}, got {actual:?}",
            fixture.name
        );
        let first = first.context("reference search had no first result")?;
        return Ok(Timing {
            started: start,
            first: if checks_only {
                0.0
            } else {
                first.saturating_duration_since(start).as_secs_f64()
            },
            complete: if checks_only {
                0.0
            } else {
                answer.last.saturating_duration_since(start).as_secs_f64()
            },
            interruptions,
        });
    }
}

fn session(
    binary: &Path,
    project: Project,
    files: usize,
    name: &'static str,
    profile_search: bool,
    checks_only: bool,
) -> Result<Vec<Figure>> {
    let workspace = tempfile::tempdir()?;
    let runtime = tempfile::tempdir()?;
    let fixture = Fixture::generate(workspace.path(), project, files, name)?;
    let mut command = Command::new(binary);
    command
        .arg("lsp")
        .env("VLIE_NO_RELEASE_CHECK", "1")
        .current_dir(workspace.path())
        .env("XDG_CACHE_HOME", runtime.path())
        .env("VLIE_NO_DAEMON", "1");
    if profile_search {
        command.env("VLIE_LOG", "warn,vlie_service::references=debug");
    }
    let log = runtime.path().join("lsp.log");
    let mut client = Client::spawn(command, Some(&log), Box::new(reply_to))?;
    client.request("initialize", json!({"rootUri": file_uri(workspace.path()), "trace": "messages", "capabilities": {}, "initializationOptions": {"trusted": false}}), TIMEOUT)?.result.map_err(|error| anyhow::anyhow!("initialize: {error}"))?;
    client.notify("initialized", json!({}))?;
    let opened = client.open(
        &fixture.declaration.uri,
        fixture.declaration.language,
        &fixture.declaration.text,
    )?;
    let indexed = client.wait_notification(TIMEOUT, indexed_event)?;
    ensure!(
        indexed.value["params"]["message"] == format!("indexed {files} files"),
        "unexpected index: {}",
        indexed.value
    );
    let indexing = if checks_only {
        0.0
    } else {
        indexed
            .first
            .saturating_duration_since(opened)
            .as_secs_f64()
    };
    let first = request(&mut client, &fixture, 0, checks_only)
        .with_context(|| format!("first search for {name} in {}", project.name()))?;
    // Collection can mutate the snapshot; subsequent requests measure the settled workspace.
    client.wait_notification(TIMEOUT, |event| {
        event["method"] == "$/logTrace" && event["params"]["message"] == "usage collection finished"
    })?;
    let repeated = (1..=REPEATS)
        .map(|token| request(&mut client, &fixture, token, checks_only))
        .collect::<Result<Vec<_>>>()?;
    // Move the use by one line. The expected range changes, so an outdated answer fails.
    let mut fixture = fixture;
    client.open(&fixture.user.uri, fixture.user.language, &fixture.user.text)?;
    fixture.user.text.insert(0, '\n');
    let edited = client.change(&fixture.user.uri, json!([{"text": fixture.user.text}]))?;
    let after_edit = request(&mut client, &fixture, REPEATS + 1, checks_only)?;
    let edit_delay = (!checks_only).then(|| edited.elapsed().as_secs_f64());
    let interruptions = first.interruptions
        + after_edit.interruptions
        + repeated.iter().map(|r| r.interruptions).sum::<usize>();
    client.finish_checked(TIMEOUT)?;
    if profile_search {
        for line in fs::read_to_string(&log)?
            .lines()
            .filter(|line| line.contains("reference search completed"))
        {
            writeln!(std::io::stderr(), "{line}").expect("failed printing to stderr");
        }
    }
    if checks_only {
        return Ok(vec![Figure::new(
            INTERRUPTED,
            Unit::Count,
            vec![interruptions as f64],
        )]);
    }
    let mut figures = vec![
        Figure::new("index wait", Unit::Seconds, vec![indexing]),
        Figure::new(
            "open to first result",
            Unit::Seconds,
            vec![
                first
                    .started
                    .saturating_duration_since(opened)
                    .as_secs_f64()
                    + first.first,
            ],
        ),
        Figure::new(
            "open to complete",
            Unit::Seconds,
            vec![
                first
                    .started
                    .saturating_duration_since(opened)
                    .as_secs_f64()
                    + first.complete,
            ],
        ),
        Figure::new(
            "edit to complete",
            Unit::Seconds,
            vec![edit_delay.unwrap_or_default()],
        ),
        Figure::new(INTERRUPTED, Unit::Count, vec![interruptions as f64]),
    ];
    for (phase, timing) in [("first", first), ("edited", after_edit)] {
        figures.push(Figure::new(
            format!("{phase} first result"),
            Unit::Seconds,
            vec![timing.first],
        ));
        figures.push(Figure::new(
            format!("{phase} complete"),
            Unit::Seconds,
            vec![timing.complete],
        ));
    }
    for (name, samples) in [
        (
            "repeated first result",
            repeated.iter().map(|r| r.first).collect::<Vec<_>>(),
        ),
        (
            "repeated complete",
            repeated.iter().map(|r| r.complete).collect(),
        ),
    ] {
        figures.push(Figure::new(
            format!("p95 {name}"),
            Unit::Seconds,
            vec![percentile(&samples, 0.95)],
        ));
        figures.push(Figure::new(
            format!("p50 {name}"),
            Unit::Seconds,
            vec![percentile(&samples, 0.50)],
        ));
    }
    Ok(figures)
}

pub(super) fn run(args: ReferencesArgs) -> Result<()> {
    ensure!(
        args.mixed_files >= 3,
        "the mixed workspace needs at least three files"
    );
    ensure!(
        !args.gate || args.mixed_files == REFERENCE_MIXED_FILES,
        "the gate requires the {REFERENCE_MIXED_FILES}-file mixed workspace"
    );
    let root = super::probe::workspace_root()?;
    let (binary, profile) = if args.gate {
        (super::probe::release_binary(&root)?, "release")
    } else {
        super::probe::benchmark_binary(&root)?
    };
    let conditions = Conditions::current(profile, None, true);
    writeln!(std::io::stdout(), "{}", conditions.describe()).expect("failed printing to stdout");
    let mut projects = Vec::new();
    let mut failures = Vec::new();
    for (project, files) in [
        (Project::Java, SMALL_FILES),
        (Project::Kotlin, SMALL_FILES),
        (Project::Mixed, args.mixed_files),
    ] {
        let names: &[&str] = if matches!(project, Project::Java) {
            &["rareMarker", "value", "packageOnly"]
        } else {
            &["rareMarker", "value"]
        };
        for &name in names {
            let title = format!("{} ({files} files), {name}", project.name());
            writeln!(std::io::stdout(), "{title}").expect("failed printing to stdout");
            let reference = matches!(project, Project::Mixed) && files == REFERENCE_MIXED_FILES;
            let mut budgets = budgets(name, reference);
            if args.checks_only {
                budgets.retain(|(name, _)| *name == INTERRUPTED);
            }
            match session(
                &binary,
                project,
                files,
                name,
                args.profile_search,
                args.checks_only,
            ) {
                Ok(figures) => {
                    let figures = with_budgets(figures, &budgets);
                    for figure in &figures {
                        match figure.unit {
                            Unit::Seconds => {
                                writeln!(
                                    std::io::stdout(),
                                    "  {}: {:.2} ms",
                                    figure.name,
                                    figure.samples[0] * 1000.0
                                )
                                .expect("failed printing to stdout");
                            }
                            _ => writeln!(
                                std::io::stdout(),
                                "  {}: {}",
                                figure.name,
                                figure.samples[0]
                            )
                            .expect("failed printing to stdout"),
                        }
                    }
                    if args.gate
                        && let Err(error) = check_budgets(&budgets, &figures)
                    {
                        failures.push(format!("{title}: {error}"));
                    }
                    projects.push(ProjectRecord {
                        language: None,
                        invalid_reason: None,
                        name: title,
                        figures,
                    });
                }
                Err(error) => {
                    failures.push(format!("{title}: {error:#}"));
                    projects.push(ProjectRecord {
                        language: None,
                        invalid_reason: Some(format!("{error:#}")),
                        name: title,
                        figures: Vec::new(),
                    });
                }
            }
        }
    }
    let record = Record {
        kind: "references".into(),
        label: args.label,
        gated: args.gate,
        conditions,
        projects,
    };
    writeln!(std::io::stdout(), "saved {}", record.save(&root)?.display())
        .expect("failed printing to stdout");
    writeln!(std::io::stdout()).expect("failed printing to stdout");
    summary::emit(&render_summary_mode(&record, &failures, args.checks_only))?;
    ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

/// The figures a search for `name` is judged by, each with its budget.
/// `reference` is the fixed mixed workspace, which the cold budget names.
pub fn budgets(name: &str, reference: bool) -> Vec<(&'static str, Bound)> {
    let mut budgets = vec![(INTERRUPTED, Bound::at_most(0.0))];
    let repeated = match name {
        "packageOnly" => Budget::PackageReferences,
        "value" => Budget::PublicReferences,
        _ => return budgets,
    };
    budgets.push(("p95 repeated complete", repeated.bound()));
    if reference && name == "value" {
        budgets.push(("first complete", Budget::ColdPublicReferences.bound()));
    }
    budgets
}

/// `figures` with each of `budgets` beside the figure it judges.
pub fn with_budgets(figures: Vec<Figure>, budgets: &[(&str, Bound)]) -> Vec<Figure> {
    figures
        .into_iter()
        .map(|figure| {
            let budget = budgets
                .iter()
                .find_map(|&(name, bound)| (name == figure.name).then_some(bound));
            figure.with_budget(budget)
        })
        .collect()
}

/// Fails when a figure `budgets` names is missing or misses its budget.
pub fn check_budgets(budgets: &[(&str, Bound)], figures: &[Figure]) -> Result<()> {
    for &(name, bound) in budgets {
        let figure = figures
            .iter()
            .find(|figure| figure.name == name)
            .with_context(|| format!("{name} is missing"))?;
        ensure!(
            figure.measured().is_some_and(|value| bound.admits(value)),
            "{name}: {}",
            cell(Some(figure))
        );
    }
    Ok(())
}

/// The figures the summary shows, with their column titles.
const COLUMNS: &[(&str, &str)] = &[
    ("First answer", "first complete"),
    ("Repeated p50", "p50 repeated complete"),
    ("Repeated p95", "p95 repeated complete"),
    ("After an edit", "edited complete"),
    ("Interrupted", INTERRUPTED),
];

/// The Markdown result: one row per project and name searched for, then each
/// failure.
pub fn render_summary(record: &Record, failures: &[String]) -> String {
    render_summary_mode(record, failures, false)
}

fn render_summary_mode(record: &Record, failures: &[String], checks_only: bool) -> String {
    let mut out = format!(
        "## Reference search\n\n{}\n\n",
        record.conditions.describe()
    );
    if !record.gated {
        out.push_str("This run doesn't enforce the limits.\n\n");
    }
    let columns: Vec<_> = COLUMNS
        .iter()
        .filter(|(_, name)| !checks_only || *name == INTERRUPTED)
        .copied()
        .collect();
    let titles: Vec<&str> = columns.iter().map(|&(title, _)| title).collect();
    let _ = writeln!(out, "| Project | {} | Result |", titles.join(" | "));
    let _ = writeln!(out, "| --- |{} --- |", " ---: |".repeat(columns.len()));
    for project in &record.projects {
        let cells: Vec<String> = columns
            .iter()
            .map(|&(_, name)| cell(project.figure(name)))
            .collect();
        let passed =
            project.invalid_reason.is_none() && project.figures.iter().all(Figure::meets_budget);
        let _ = writeln!(
            out,
            "| {} | {} | {} |",
            project.name,
            cells.join(" | "),
            if passed { "PASS" } else { "FAIL" }
        );
    }
    for failure in failures {
        let _ = writeln!(out, "\n- {failure}");
    }
    out
}

/// A figure's value, with its limit when it has one.
fn cell(figure: Option<&Figure>) -> String {
    let Some((figure, value)) = figure.and_then(|figure| Some((figure, figure.measured()?))) else {
        return "missing".to_string();
    };
    let value = figure.unit.show(value);
    match figure.budget {
        Some(budget) if budget.inclusive => {
            format!("{value} (limit {})", figure.unit.show(budget.limit))
        }
        Some(budget) => format!("{value} (limit < {})", figure.unit.show(budget.limit)),
        None => value,
    }
}
