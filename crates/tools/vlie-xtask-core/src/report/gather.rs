// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads the artifacts of a run: one folder for each, with the artifact's name.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufReader, ErrorKind};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;

use super::expected::{self, Expected};
use super::inputs::{
    Budget, BuildInfoFile, CacheFile, CachePlan, Conditions, CorpusProject, CorpusRun, Figure,
    NeededJob, OracleRun, PgoTimes, Project, Record, Unit,
};
use super::performance::Measured;
use super::schema::{
    Artifact, ArtifactStatus, Attestation, Binary, BuildInfo, CacheUse, Cause, CompilerCache,
    Corpus, Count, Finding, Input, Job, Measurement, Oracle, PgoCompare, Pipeline, Section,
    Sections, Signing, Status, Trial,
};

/// The most seconds until the first correct diagnostic with filled caches
/// (`REQ-2043`).
const FIRST_USE_LIMIT: f64 = 60.0;
const FIRST_USE_PROJECTS: [&str; 3] = ["maven", "gradle", "android"];

/// The suites of the compiler oracle, each in one or more shards.
const ORACLE_SUITES: [&str; 3] = ["javac", "kotlin", "mixed"];

/// The artifact of the coverage reports.
const COVERAGE: &str = "coverage-report";

/// Everything that the artifacts and the jobs say.
#[derive(Default)]
pub(super) struct Gathered {
    /// Whether the gate of a nightly run found nothing to check.
    pub(super) idle: bool,
    pub(super) findings: Vec<Finding>,
    pub(super) jobs: Vec<Job>,
    pub(super) artifacts: Vec<Artifact>,
    pub(super) binaries: Vec<Binary>,
    pub(super) cache: Option<CacheUse>,
    pub(super) sections: Sections,
    pub(super) measured: Vec<Measured>,
    /// The short Markdown of the coverage reports, if the run has them.
    pub(super) coverage: Option<String>,
}

/// Reads the artifacts in `directory` of a run of `pipeline` with these `jobs`.
/// What can't be read is a finding, so that there is a report of every run.
pub(super) fn gather(
    pipeline: Pipeline,
    directory: &Path,
    jobs: &BTreeMap<String, NeededJob>,
) -> Gathered {
    let gate = jobs.get("gate").and_then(|gate| gate.outputs.get("run"));
    let mut gathered = Gathered {
        idle: pipeline == Pipeline::Nightly && gate.is_some_and(|run| run == "false"),
        ..Gathered::default()
    };
    gathered.read_jobs(pipeline, jobs);
    let mut verifications = BTreeMap::new();
    let mut found = BTreeSet::new();
    let folders = entries(directory).unwrap_or_else(|error| {
        let message = format!("the artifacts can't be read: {error:#}");
        gathered
            .findings
            .push(Finding::fail(Section::Jobs, message));
        BTreeMap::new()
    });
    for (name, folder) in folders {
        if folder.is_dir() {
            gathered.read_artifact(pipeline, &name, &folder, &mut verifications);
            found.insert(name);
        }
    }
    // A pattern matching one artifact may extract its file directly into
    // the download directory.
    let single_cache = directory.join("cache-use.json");
    if single_cache.is_file() {
        match read_json::<CacheFile>(&single_cache) {
            Ok(usage) => gathered.add_cache("Compiler build", &usage),
            Err(error) => gathered.report_malformed("cache-use.json", Section::Cache, &error),
        }
    }
    let debug_compiled = ["binaries", "debug-binaries"].iter().any(|name| {
        jobs.get(*name)
            .and_then(|job| job.outputs.get("debug-compiled"))
            .is_some_and(|compiled| compiled == "true")
    });
    if debug_compiled && !gathered.has_cache("cache-use-debug", "Debug build") {
        gathered.add_cache("Debug build", &CacheFile::default());
    }
    let plan = directory.join("coverage-plan/plan.json");
    if plan.is_file() {
        match read_json::<CachePlan>(&plan) {
            Ok(plan) => {
                for (index, job) in plan.jobs.into_iter().enumerate() {
                    let artifact = format!("cache-use-coverage-part-{index}");
                    if !gathered.has_cache(&artifact, &job.name) {
                        gathered.add_cache(&job.name, &CacheFile::default());
                    }
                }
            }
            Err(error) => gathered.report_malformed("coverage-plan", Section::Cache, &error),
        }
    }
    gathered.check_signing(pipeline, &verifications);
    // A coverage job that passed has its reports. One that failed is a finding
    // of its own, and a release has none.
    let coverage = jobs.get("coverage");
    if pipeline != Pipeline::Release
        && coverage.is_some_and(|job| job.result == "success")
        && !found.contains(COVERAGE)
    {
        gathered.lacks(
            pipeline,
            Section::Coverage,
            COVERAGE,
            ("coverage", coverage),
            Status::Warn,
        );
    }
    for expected in expected::artifacts(pipeline) {
        if found.contains(expected.artifact) {
            gathered.check_kinds(expected);
        } else {
            gathered.lacks(
                pipeline,
                expected.section,
                expected.artifact,
                (expected.job, jobs.get(expected.job)),
                expected.severity,
            );
        }
    }
    match pipeline {
        Pipeline::Ci => {}
        Pipeline::Nightly => gathered.check_oracle(&found, jobs),
        Pipeline::Prepare | Pipeline::Release => {
            if gathered.sections.build_info.is_none() {
                gathered.lacks(
                    pipeline,
                    Section::BuildInfo,
                    "build-info.json",
                    ("packaging", jobs.get("packaging")),
                    Status::Fail,
                );
            }
        }
    }
    gathered
}

impl Gathered {
    /// Statistics read by their artifact identity or their subject name
    /// when the download contained just one file.
    fn has_cache(&self, artifact: &str, name: &str) -> bool {
        self.artifacts
            .iter()
            .any(|entry| entry.name == artifact && entry.status == ArtifactStatus::Read)
            || self
                .cache
                .as_ref()
                .is_some_and(|cache| cache.compiler.iter().any(|entry| entry.name == name))
    }

    fn read_jobs(&mut self, pipeline: Pipeline, jobs: &BTreeMap<String, NeededJob>) {
        for (name, job) in jobs {
            if !matches!(job.result.as_str(), "success" | "skipped") {
                let message = format!("{name} ended with {}", job.result);
                let cause = Cause::Job(name.clone());
                self.findings
                    .push(Finding::fail(Section::Jobs, message).caused_by(cause));
            }
            self.jobs.push(Job {
                name: name.clone(),
                result: job.result.clone(),
            });
        }
        if pipeline == Pipeline::Release {
            let result = |name: &str| jobs.get(name).map(|job| job.result.clone());
            self.sections.attestation = Some(Attestation {
                provenance: result("provenance"),
                sbom: result("sbom"),
                verification: result("verify"),
            });
        }
    }

    fn read_artifact(
        &mut self,
        pipeline: Pipeline,
        name: &str,
        folder: &Path,
        verifications: &mut BTreeMap<String, String>,
    ) {
        // The distribution has the build's identity as its name.
        let build_info = folder.join("build-info.json");
        if build_info.is_file() {
            let files = Ok(vec![build_info]);
            self.read(name, Section::BuildInfo, files, Self::add_build_info);
        }
        if let Some(platform) = name.strip_prefix("binary-") {
            let profile = if pipeline == Pipeline::Release {
                "dist"
            } else {
                "debug"
            };
            self.read_binaries(name, folder, platform, profile);
        } else if let Some(system) = name.strip_prefix("release-binaries-") {
            self.read_binaries(name, folder, system, "release");
        } else if name == "debug-binaries" {
            self.read_binaries(name, folder, "Linux", "debug");
        } else if let Some(language) = name.strip_prefix("corpus-report-") {
            let files = Ok(vec![folder.join("report.json")]);
            self.read(name, Section::Corpus, files, |this, _, run| {
                this.add_corpus(language, run);
                Ok(())
            });
        } else if name.starts_with("oracle-") && name != "oracle-binaries" {
            let mut files = json_files(folder);
            if let Ok(files) = &mut files {
                files.retain(|file| stem(file).starts_with("report-"));
            }
            self.read(name, Section::Oracle, files, Self::add_oracle);
        } else if let Some(section) = benchmark_section(name) {
            self.read(name, section, json_files(folder), |this, _, record| {
                this.add_record(name, section, record);
                Ok(())
            });
        } else if name == COVERAGE {
            self.read_coverage(name, folder);
        } else if matches!(name, "first-use-timings" | "first-use-checks") {
            let files = Ok(vec![folder.join("first-use.json")]);
            self.read(name, Section::FirstUse, files, |this, _, trials| {
                this.add_first_use(trials, name == "first-use-checks");
                Ok(())
            });
        } else if name == "pgo-compare" {
            let files = json_files(folder);
            self.read(name, Section::PgoCompare, files, Self::add_pgo);
        } else if let Some(job) = name.strip_prefix("cache-use-") {
            self.read(
                name,
                Section::Cache,
                json_files(folder),
                |this, _, usage| {
                    this.add_cache(job, &usage);
                    Ok(())
                },
            );
        } else if let Some(platform) = name.strip_prefix("verification-") {
            let file = folder.join(format!("{platform}.txt"));
            let text =
                fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()));
            let text = text.map(|text| {
                verifications.insert(platform.to_owned(), text.trim().to_owned());
            });
            self.record(name, Section::Signing, &text);
        }
    }

    /// Reads each of the JSON `files` of an artifact with `add`.
    fn read<T: DeserializeOwned>(
        &mut self,
        artifact: &str,
        section: Section,
        files: Result<Vec<PathBuf>>,
        mut add: impl FnMut(&mut Self, &str, T) -> Result<()>,
    ) {
        let files = files.and_then(|files| {
            anyhow::ensure!(
                !files.is_empty(),
                "it holds no JSON file that the report reads"
            );
            Ok(files)
        });
        let files = match files {
            Ok(files) => files,
            Err(error) => return self.record(artifact, section, &Err(error)),
        };
        let mut result = Ok(());
        for file in files {
            let read = read_json(&file).and_then(|value| add(self, stem(&file), value));
            if let Err(error) = read {
                // Each malformed file is a finding of its own.
                if let Err(earlier) = std::mem::replace(&mut result, Err(error)) {
                    self.report_malformed(artifact, section, &earlier);
                }
            }
        }
        self.record(artifact, section, &result);
    }

    /// Notes that an artifact was read, or why it couldn't be.
    fn record(&mut self, name: &str, section: Section, result: &Result<()>) {
        let status = match result {
            Ok(()) => ArtifactStatus::Read,
            Err(error) => {
                self.report_malformed(name, section, error);
                ArtifactStatus::Malformed
            }
        };
        self.artifacts.push(Artifact {
            name: name.to_owned(),
            section,
            status,
        });
    }

    fn report_malformed(&mut self, artifact: &str, section: Section, error: &anyhow::Error) {
        let message = format!("the artifact {artifact} is malformed: {error:#}");
        let finding = if section == Section::Cache {
            Finding::warn(section, message)
        } else {
            Finding::fail(section, message)
        };
        self.findings.push(finding.caused_by(Cause::Artifact));
    }

    /// Notes that `artifact` isn't there, which is right when the run didn't
    /// need its job. A night that has something to check needs every job, so
    /// one that was skipped there leaves a gap.
    fn lacks(
        &mut self,
        pipeline: Pipeline,
        section: Section,
        artifact: &str,
        (name, job): (&str, Option<&NeededJob>),
        severity: Status,
    ) {
        let result = job.map(|job| job.result.as_str());
        let is_unneeded = if pipeline == Pipeline::Nightly {
            self.idle
        } else {
            result == Some("skipped")
        };
        let status = if is_unneeded {
            ArtifactStatus::Skipped
        } else {
            let job = result.map_or_else(
                || format!("the report has no result of its job {name}"),
                |result| format!("the result of its job {name} is {result}"),
            );
            let message = format!("{artifact} is missing, and {job}");
            let finding = Finding::new(severity, section, message);
            self.findings.push(finding.caused_by(Cause::Artifact));
            ArtifactStatus::Missing
        };
        self.artifacts.push(Artifact {
            name: artifact.to_owned(),
            section,
            status,
        });
    }

    /// The benchmark records that a job writes one after another are all there.
    fn check_kinds(&mut self, expected: &Expected) {
        // A malformed file is reported on its own.
        let is_read = |artifact: &Artifact| {
            artifact.name == expected.artifact && artifact.status == ArtifactStatus::Read
        };
        let Some(artifact) = self.artifacts.iter_mut().find(|artifact| is_read(artifact)) else {
            return;
        };
        for kind in expected.kinds {
            let is_there = self.measured.iter().any(|measured| {
                measured.artifact == expected.artifact && measured.record.kind == *kind
            });
            if !is_there {
                artifact.status = ArtifactStatus::Malformed;
                let message = format!("{} holds no record of `{kind}`", expected.artifact);
                let finding = Finding::fail(expected.section, message);
                self.findings.push(finding.caused_by(Cause::Artifact));
            }
        }
    }

    /// Every shard of every suite of the oracle is there.
    fn check_oracle(&mut self, found: &BTreeSet<String>, jobs: &BTreeMap<String, NeededJob>) {
        for suite in ORACLE_SUITES {
            let prefix = format!("oracle-{suite}-");
            let shards = found.iter().find_map(|name| {
                let (_, shards) = name.strip_prefix(&prefix)?.split_once("-of-")?;
                shards.parse().ok()
            });
            for shard in 1..=shards.unwrap_or(1_u32) {
                let name = match shards {
                    Some(shards) => format!("{prefix}{shard}-of-{shards}"),
                    None => format!("oracle-{suite}"),
                };
                if !found.contains(&name) {
                    self.lacks(
                        Pipeline::Nightly,
                        Section::Oracle,
                        &name,
                        (expected::ORACLE, jobs.get(expected::ORACLE)),
                        Status::Fail,
                    );
                }
            }
        }
    }

    fn read_binaries(
        &mut self,
        artifact: &str,
        folder: &Path,
        platform: &str,
        profile: &'static str,
    ) {
        let mut result = Ok(());
        for name in ["vlie", "vlied"] {
            let files = [folder.join(name), folder.join(format!("{name}.exe"))];
            let mut found = files.iter().filter_map(|file| file.metadata().ok());
            if let Some(file) = found.find(fs::Metadata::is_file) {
                self.binaries.push(Binary {
                    platform: platform.to_owned(),
                    profile,
                    name,
                    bytes: file.len(),
                });
            } else {
                result = Err(anyhow::anyhow!("it lacks `{name}`"));
            }
        }
        self.record(artifact, Section::Binaries, &result);
    }

    fn add_corpus(&mut self, language: &str, run: CorpusRun) {
        let mut projects = run.projects;
        projects.retain(|project| !project.determinism);
        let names = |matches: fn(&CorpusProject) -> bool| -> Vec<String> {
            projects
                .iter()
                .filter(|project| matches(project))
                .map(|project| project.name.clone())
                .collect()
        };
        let sum = |value: fn(&CorpusProject) -> u64| projects.iter().map(value).sum();
        let corpus = Corpus {
            language: language.to_owned(),
            projects: projects.len(),
            lines: sum(|project| project.lines),
            duration_secs: projects.iter().map(|project| project.duration_secs).sum(),
            peak_rss_bytes: projects
                .iter()
                .map(|project| project.peak_rss_bytes)
                .max()
                .unwrap_or_default(),
            errors: sum(|project| project.counted),
            added: sum(|project| project.added),
            fixed: sum(|project| project.fixed),
            crashed: names(|project| project.crashed),
            regressed: names(|project| {
                !project.crashed && project.has_baseline && (project.regressed || project.added > 0)
            }),
            without_baseline: names(|project| {
                !project.crashed && !project.has_baseline && project.counted > 0
            }),
            unsynced: names(|project| project.sync == "unsynced"),
            without_result: run.without_result,
        };
        for (projects, problem) in [
            (&corpus.without_result, "left no result"),
            (&corpus.crashed, "crashed"),
            (&corpus.regressed, "reported errors that the baseline lacks"),
            (
                &corpus.without_baseline,
                "reported errors and have no baseline",
            ),
        ] {
            if !projects.is_empty() {
                let projects = projects.join(", ");
                let message = format!("{language} projects that {problem}: {projects}");
                let finding = Finding::fail(Section::Corpus, message);
                self.findings.push(finding.caused_by(Cause::Verdict));
            }
        }
        self.sections.corpus.push(corpus);
    }

    fn add_oracle(&mut self, file: &str, run: OracleRun) -> Result<()> {
        let shard = file.trim_start_matches("report-").to_owned();
        let failed = run.failed_runs.len();
        // The comparison leaves out what such a run was about, so its figures
        // say nothing of it.
        if failed > 0 {
            let message = format!("{shard}: {failed} tool runs gave no verdict");
            let finding = Finding::warn(Section::Oracle, message);
            self.findings.push(finding.caused_by(Cause::Verdict));
        }
        let mut counts: BTreeMap<String, u64> = BTreeMap::new();
        let compilers = if let Some(javac) = run.javac {
            for tally in run.keys.into_values() {
                for (verdict, count) in tally.verdicts {
                    *counts.entry(verdict).or_default() += count;
                }
            }
            counts.extend([
                ("examples".to_owned(), run.examples),
                ("level_false_positive".to_owned(), run.level_false_positive),
                ("level_false_negative".to_owned(), run.level_false_negative),
                (
                    "warning_only_lines_with_vlie_error".to_owned(),
                    run.warning_only_lines_with_vlie_error,
                ),
            ]);
            vec![javac]
        } else {
            counts = run
                .summary
                .context("it has neither `summary` nor `javac`")?;
            let invalid = u64::try_from(run.invalid_comparisons.len())?;
            counts.insert("invalid_comparisons".to_owned(), invalid);
            run.versions
                .iter()
                .map(|(compiler, version)| format!("{compiler} {version}"))
                .collect()
        };
        counts.insert("failed_runs".to_owned(), u64::try_from(failed)?);
        self.sections.oracle.push(Oracle {
            shard,
            compilers,
            counts: counts
                .into_iter()
                .map(|(name, value)| Count { name, value })
                .collect(),
        });
        Ok(())
    }

    /// Takes over the short Markdown of the coverage reports.
    fn read_coverage(&mut self, name: &str, folder: &Path) {
        let brief = fs::read_to_string(folder.join("brief.md"))
            .map_err(|error| error.to_string())
            .and_then(|brief| {
                if brief.starts_with("## Test coverage") {
                    Ok(brief)
                } else {
                    Err("it holds no figures".to_owned())
                }
            });
        let status = match brief {
            Ok(brief) => {
                if brief.starts_with("## Test coverage\n\nCoverage unavailable.") {
                    self.findings.push(
                        Finding::warn(Section::Coverage, "coverage measurement is incomplete")
                            .caused_by(Cause::Artifact),
                    );
                }
                self.coverage = Some(brief);
                ArtifactStatus::Read
            }
            Err(error) => {
                let message = format!("the coverage report can't be read: {error}");
                let finding = Finding::warn(Section::Coverage, message);
                self.findings.push(finding.caused_by(Cause::Artifact));
                ArtifactStatus::Malformed
            }
        };
        self.artifacts.push(Artifact {
            name: name.to_owned(),
            section: Section::Coverage,
            status,
        });
    }

    fn add_record(&mut self, artifact: &str, section: Section, record: Record) {
        let measurement = Measurement {
            kind: record.kind.clone(),
            label: record.label.clone(),
            gated: record.gated,
            conditions: record.conditions.clone(),
            inputs: record
                .projects
                .iter()
                .map(|project| Input {
                    name: project.name.clone(),
                    language: project.language.clone(),
                    invalid_reason: project.invalid_reason.clone(),
                })
                .collect(),
        };
        let sections = &mut self.sections;
        match section {
            Section::Memory => sections.memory.push(measurement),
            Section::References => sections.references.push(measurement),
            Section::KotlinProbes => sections.kotlin_probes.push(measurement),
            _ => sections.lsp_budgets.push(measurement),
        }
        self.measured.push(Measured {
            artifact: artifact.to_owned(),
            section,
            is_compared: true,
            record,
        });
    }

    /// The trials, and their budget as a record of the kind `first-use`. The
    /// trials don't say what machine they ran on, so no comparison uses them
    /// (`REQ-3920`). A trial that failed is a finding, and no budget judges it.
    fn add_first_use(&mut self, trials: Vec<Trial>, checks_only: bool) {
        for project in FIRST_USE_PROJECTS {
            for cache in ["cold", "cached"] {
                let is_it = |trial: &&Trial| trial.project == project && trial.cache == cache;
                let problem: &str = match trials.iter().find(is_it) {
                    None => "wasn't measured",
                    Some(Trial {
                        error: Some(error), ..
                    }) => &format!("failed: {error}"),
                    Some(trial)
                        if checks_only
                            && !(trial.checks_only
                                && trial.installed == Some(true)
                                && trial.trusted == Some(true)
                                && trial.sync_accept_event.is_some()
                                && trial.sync_start_event.is_some()
                                && trial
                                    .first_syntax_event
                                    .zip(trial.sync_end_event)
                                    .is_some_and(|(syntax, sync)| syntax < sync)
                                && trial
                                    .sync_end_event
                                    .zip(trial.first_correct_semantic_event)
                                    .is_some_and(|(sync, semantic)| sync < semantic)) =>
                    {
                        "has missing or out-of-order first-use events"
                    }
                    Some(_) => continue,
                };
                let message = format!("the {cache} first use of {project} {problem}");
                let finding = Finding::fail(Section::FirstUse, message);
                self.findings.push(finding.caused_by(Cause::Verdict));
            }
        }
        let projects: Vec<Project> = trials
            .iter()
            .filter(|_| !checks_only)
            .filter(|trial| trial.cache == "cached" && trial.error.is_none())
            .map(|trial| Project {
                name: format!("{} ({})", trial.project, trial.cache),
                language: None,
                invalid_reason: None,
                figures: vec![Figure {
                    name: "first correct diagnostic".to_owned(),
                    unit: Unit::Seconds,
                    samples: trial.first_correct_semantic_s.into_iter().collect(),
                    budget: Some(Budget {
                        limit: FIRST_USE_LIMIT,
                        inclusive: true,
                    }),
                }],
            })
            .collect();
        if !projects.is_empty() {
            self.measured.push(Measured {
                artifact: "first-use-timings".to_owned(),
                section: Section::FirstUse,
                is_compared: false,
                record: Record {
                    kind: "first-use".to_owned(),
                    label: "first-use".to_owned(),
                    gated: true,
                    conditions: Conditions::default(),
                    projects,
                },
            });
        }
        self.sections.first_use = trials;
    }

    fn add_pgo(&mut self, _file: &str, times: PgoTimes) -> Result<()> {
        anyhow::ensure!(times.baseline_ms > 0.0, "the baseline took no time");
        let ratio = times.optimized_ms / times.baseline_ms;
        if ratio >= 1.0 {
            let message = format!(
                "the build with {} for {} takes {ratio:.3} of the plain one's time",
                times.passes.join(" and "),
                times.platform
            );
            self.findings
                .push(Finding::warn(Section::PgoCompare, message));
        }
        self.sections.pgo_compare.push(PgoCompare {
            platform: times.platform,
            passes: times.passes,
            runs: times.runs,
            baseline_ms: times.baseline_ms,
            optimized_ms: times.optimized_ms,
            ratio,
        });
        Ok(())
    }

    /// Adds what the artifact `cache-use-<job>` says.
    fn add_cache(&mut self, job: &str, usage: &CacheFile) {
        let cache = self.cache.get_or_insert_default();
        cache.compiler.push(CompilerCache {
            name: usage.name.clone().unwrap_or_else(|| job.to_owned()),
            hits: usage
                .stats
                .as_ref()
                .map(|stats| stats.cache_hits.counts.values().sum()),
            misses: usage
                .stats
                .as_ref()
                .map(|stats| stats.cache_misses.counts.values().sum()),
            bytes: usage.cache_size,
        });
    }

    fn add_build_info(&mut self, _file: &str, info: BuildInfoFile) -> Result<()> {
        self.sections.signing = info
            .signing
            .into_iter()
            .map(|(platform, status)| Signing {
                platform,
                status,
                verification: None,
            })
            .collect();
        self.sections.build_info = Some(BuildInfo {
            version: info.version,
            build_id: info.build_id,
            commit: info.commit,
        });
        Ok(())
    }

    /// Adds what the check of each final archive said, and warns of a release
    /// for macOS or Windows without a signature.
    fn check_signing(&mut self, pipeline: Pipeline, verifications: &BTreeMap<String, String>) {
        for signing in &mut self.sections.signing {
            let Signing {
                platform, status, ..
            } = &*signing;
            let signed = match platform.split('-').next() {
                Some("darwin") => status == "signed and notarized",
                Some("win32") => status == "signed",
                _ => true,
            };
            if pipeline == Pipeline::Release && !signed {
                let message = format!("the binaries for {platform} are {status}");
                self.findings.push(Finding::warn(Section::Signing, message));
            }
            signing.verification = verifications.get(&signing.platform).cloned();
        }
    }
}

/// The section of the benchmark records in the artifact `name`, if it has any.
fn benchmark_section(name: &str) -> Option<Section> {
    if name.starts_with("lsp-") {
        Some(if name.ends_with("-references") {
            Section::References
        } else {
            Section::LspBudgets
        })
    } else if name.starts_with("kotlin-probes-") {
        Some(Section::KotlinProbes)
    } else if name.starts_with("memory-") {
        Some(Section::Memory)
    } else {
        None
    }
}

/// The entries of a directory by name. A directory that doesn't exist has none:
/// a download that matches no artifact makes no directory.
fn entries(directory: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let context = || format!("reading {}", directory.display());
    let entries = match fs::read_dir(directory) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        entries => entries.with_context(context)?,
    };
    entries
        .map(|entry| {
            let entry = entry.with_context(context)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, entry.path()))
        })
        .collect()
}

fn json_files(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = entries(directory)?.into_values().collect();
    files.retain(|file| {
        let extension = file.extension();
        extension.is_some_and(|extension| extension == "json")
    });
    Ok(files)
}

/// The name of a file without its extension.
fn stem(file: &Path) -> &str {
    file.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
}

fn read_json<T: DeserializeOwned>(file: &Path) -> Result<T> {
    let name = || {
        file.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let reader = File::open(file).with_context(|| format!("reading {}", name()))?;
    serde_json::from_reader(BufReader::new(reader)).with_context(|| format!("parsing {}", name()))
}
