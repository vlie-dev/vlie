// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exact-answer reference searches over generated Java, Kotlin and mixed projects.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};

use crate::lsp_client::Client;

use super::budgets::Budget;
use super::lsp::{file_uri, percentile, reply_to};
use super::record::{Conditions, Figure, ProjectRecord, Record, Unit};

/// Allow cold indexing and semantic confirmation on heavily loaded hosts.
const TIMEOUT: Duration = Duration::from_secs(600);
/// Compact single-language projects for the scope and language comparison.
const SMALL_FILES: usize = 64;
/// The fixed mixed-project size used by the nightly cold-reference budget.
const REFERENCE_MIXED_FILES: usize = 2000;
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

fn request(client: &mut Client, fixture: &Fixture, token: usize) -> Result<Timing> {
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
            first: first.saturating_duration_since(start).as_secs_f64(),
            complete: answer.last.saturating_duration_since(start).as_secs_f64(),
            interruptions,
        });
    }
}

fn indexed_event(event: &Value) -> bool {
    event["method"] == "$/logTrace"
        && event["params"]["message"]
            .as_str()
            .is_some_and(|text| text.starts_with("indexed "))
}

fn session(
    binary: &Path,
    project: Project,
    files: usize,
    name: &'static str,
    profile_search: bool,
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
    let indexing = indexed
        .first
        .saturating_duration_since(opened)
        .as_secs_f64();
    let first = request(&mut client, &fixture, 0)
        .with_context(|| format!("first search for {name} in {}", project.name()))?;
    // Collection can mutate the snapshot; subsequent requests measure the settled workspace.
    client.wait_notification(TIMEOUT, |event| {
        event["method"] == "$/logTrace" && event["params"]["message"] == "usage collection finished"
    })?;
    let repeated = (1..=REPEATS)
        .map(|token| request(&mut client, &fixture, token))
        .collect::<Result<Vec<_>>>()?;
    // Move the use by one line. The expected range changes, so an outdated answer fails.
    let mut fixture = fixture;
    client.open(&fixture.user.uri, fixture.user.language, &fixture.user.text)?;
    fixture.user.text.insert(0, '\n');
    let edited = client.change(&fixture.user.uri, json!([{"text": fixture.user.text}]))?;
    let after_edit = request(&mut client, &fixture, REPEATS + 1)?;
    let edit_delay = edited.elapsed().as_secs_f64();
    let interruptions = first.interruptions
        + after_edit.interruptions
        + repeated.iter().map(|r| r.interruptions).sum::<usize>();
    client.finish_checked(TIMEOUT)?;
    if profile_search {
        for line in fs::read_to_string(&log)?
            .lines()
            .filter(|line| line.contains("reference search completed"))
        {
            eprintln!("{line}");
        }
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
        Figure::new("edit to complete", Unit::Seconds, vec![edit_delay]),
        Figure::new(
            "interrupted requests",
            Unit::Count,
            vec![interruptions as f64],
        ),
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
        (root.join("target/release/vlie").canonicalize()?, "release")
    } else {
        super::probe::benchmark_binary(&root)?
    };
    let mut conditions = Conditions::current(profile, None, true);
    if args.gate
        && let Ok(class) = std::env::var("VLIE_BENCH_RUNNER_CLASS")
    {
        conditions.machine = format!("{class}: {}", conditions.machine);
    }
    println!("{}", conditions.describe());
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
            println!("{title}");
            match session(&binary, project, files, name, args.profile_search) {
                Ok(figures) => {
                    for figure in &figures {
                        match figure.unit {
                            Unit::Seconds => {
                                println!("  {}: {:.2} ms", figure.name, figure.samples[0] * 1000.0);
                            }
                            _ => println!("  {}: {}", figure.name, figure.samples[0]),
                        }
                    }
                    if args.gate
                        && let Err(error) =
                            check_budget(name, matches!(project, Project::Mixed), &figures)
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
                Err(error) => failures.push(format!("{title}: {error:#}")),
            }
        }
    }
    let record = Record {
        kind: "references".into(),
        label: args.label,
        conditions,
        projects,
    };
    println!("saved {}", record.save(&root)?.display());
    ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

fn check_budget(name: &str, large: bool, figures: &[Figure]) -> Result<()> {
    let value = |name| {
        figures
            .iter()
            .find(|f| f.name == name)
            .and_then(Figure::stats)
            .map(|s| s.max)
    };
    ensure!(
        value("interrupted requests") == Some(0.0),
        "a reference request was interrupted"
    );
    let budget = match name {
        "packageOnly" => Budget::PackageReferences,
        "value" => Budget::PublicReferences,
        _ => return Ok(()),
    };
    ensure!(
        value("p95 repeated complete").is_some_and(|value| value < budget.seconds()),
        "reference p95 is missing or exceeded {} ms",
        budget.limit()
    );
    if large && name == "value" {
        let cold = Budget::ColdPublicReferences;
        ensure!(
            value("first complete").is_some_and(|value| value < cold.seconds()),
            "first public reference answer is missing or exceeded {} ms",
            cold.limit()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_gate_rejects_missing_interrupted_and_over_budget_answers() {
        for (name, bound) in [("packageOnly", 0.050), ("value", 0.200)] {
            let figures = |time, interruptions| {
                [
                    Figure::new("p95 repeated complete", Unit::Seconds, vec![time]),
                    Figure::new("interrupted requests", Unit::Count, vec![interruptions]),
                ]
            };
            assert!(check_budget(name, false, &figures(bound - 0.001, 0.0)).is_ok());
            assert!(check_budget(name, false, &figures(bound, 0.0)).is_err());
            assert!(check_budget(name, false, &figures(bound - 0.001, 1.0)).is_err());
            assert!(check_budget(name, false, &figures(bound, 0.0)[1..]).is_err());
        }
    }

    #[test]
    fn mixed_cold_public_gate_requires_a_complete_answer_under_five_seconds() {
        let mut figures = vec![
            Figure::new("p95 repeated complete", Unit::Seconds, vec![0.010]),
            Figure::new("interrupted requests", Unit::Count, vec![0.0]),
        ];
        assert!(check_budget("value", true, &figures).is_err());
        figures.push(Figure::new("first complete", Unit::Seconds, vec![4.999]));
        assert!(check_budget("value", true, &figures).is_ok());
        figures[2].samples[0] = 5.0;
        assert!(check_budget("value", true, &figures).is_err());
    }
}
