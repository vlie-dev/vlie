// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads the artifacts of a run: one folder for each, with the artifact's name.

mod measurements;

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;

use crate::filesystem::ReadFileSystem;

use super::expected::{self, Expected};
use super::inputs::{
    BuildInfoFile, CacheFile, CachePlan, CorpusProject, CorpusRun, NeededJob, OracleRun,
};
use super::performance::Measured;
use super::schema::{
    Artifact, ArtifactStatus, Attestation, Binary, BuildInfo, CacheUse, Cause, CompilerCache,
    Corpus, Count, Finding, Job, Oracle, Pipeline, Section, Sections, Signing, Status,
};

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
    source: &dyn ReadFileSystem,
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
    let folders = entries(source, directory).unwrap_or_else(|error| {
        let message = format!("the artifacts can't be read: {error:#}");
        gathered
            .findings
            .push(Finding::fail(Section::Jobs, message));
        BTreeMap::new()
    });
    for (name, folder) in folders {
        if source.is_dir(&folder) {
            gathered.read_artifact(source, pipeline, &name, &folder, &mut verifications);
            found.insert(name);
        }
    }
    gathered.read_cache_inventory(source, directory, jobs);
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
    /// Reads cache statistics, including direct-file downloads, and names compiling jobs without figures.
    fn read_cache_inventory(
        &mut self,
        source: &dyn ReadFileSystem,
        directory: &Path,
        jobs: &BTreeMap<String, NeededJob>,
    ) {
        // A pattern matching one artifact may extract its file directly into
        // the download directory.
        let single_cache = directory.join("cache-use.json");
        if source.file_len(&single_cache).is_some() {
            match read_json::<CacheFile>(source, &single_cache) {
                Ok(usage) => {
                    if let Err(error) = self.add_cache("Compiler build", &usage) {
                        self.report_malformed("cache-use.json", Section::Cache, &error);
                    }
                }
                Err(error) => self.report_malformed("cache-use.json", Section::Cache, &error),
            }
        }
        let debug_compiled = ["binaries", "debug-binaries"].iter().any(|name| {
            jobs.get(*name)
                .and_then(|job| job.outputs.get("debug-compiled"))
                .is_some_and(|compiled| compiled == "true")
        });
        if debug_compiled && !self.has_cache("cache-use-debug", "Debug build") {
            self.missing_cache("Debug build");
        }
        let plan = directory.join("coverage-plan/plan.json");
        if source.file_len(&plan).is_some() {
            match read_json::<CachePlan>(source, &plan) {
                Ok(plan) => {
                    for (index, job) in plan.jobs.into_iter().enumerate() {
                        let artifact = format!("cache-use-coverage-part-{index}");
                        if !self.has_cache(&artifact, &job.name) {
                            self.missing_cache(&job.name);
                        }
                    }
                }
                Err(error) => self.report_malformed("coverage-plan", Section::Cache, &error),
            }
        }
    }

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
        source: &dyn ReadFileSystem,
        pipeline: Pipeline,
        name: &str,
        folder: &Path,
        verifications: &mut BTreeMap<String, String>,
    ) {
        // The distribution has the build's identity as its name.
        let build_info = folder.join("build-info.json");
        if source.file_len(&build_info).is_some() {
            let files = Ok(vec![build_info]);
            self.read(
                source,
                name,
                Section::BuildInfo,
                files,
                Self::add_build_info,
            );
        }
        if let Some(platform) = name.strip_prefix("binary-") {
            let profile = if pipeline == Pipeline::Release {
                "dist"
            } else {
                "debug"
            };
            self.read_binaries(source, name, folder, platform, profile);
        } else if let Some(system) = name.strip_prefix("release-binaries-") {
            self.read_binaries(source, name, folder, system, "release");
        } else if name == "debug-binaries" {
            self.read_binaries(source, name, folder, "Linux", "debug");
        } else if let Some(language) = name.strip_prefix("corpus-report-") {
            let files = Ok(vec![folder.join("report.json")]);
            self.read(source, name, Section::Corpus, files, |this, _, run| {
                this.add_corpus(language, run)
            });
        } else if name.starts_with("oracle-") && name != "oracle-binaries" {
            let mut files = json_files(source, folder);
            if let Ok(files) = &mut files {
                files.retain(|file| stem(file).starts_with("report-"));
            }
            self.read(source, name, Section::Oracle, files, Self::add_oracle);
        } else if let Some(section) = benchmark_section(name) {
            self.read(
                source,
                name,
                section,
                json_files(source, folder),
                |this, _, record| this.add_record(name, section, record),
            );
        } else if name == COVERAGE {
            self.read_coverage(source, name, folder);
        } else if matches!(name, "first-use-timings" | "first-use-checks") {
            let files = Ok(vec![folder.join("first-use.json")]);
            self.read(source, name, Section::FirstUse, files, |this, _, trials| {
                this.add_first_use(trials, name == "first-use-checks");
                Ok(())
            });
        } else if name == "pgo-compare" {
            let files = json_files(source, folder);
            self.read(source, name, Section::PgoCompare, files, Self::add_pgo);
        } else if let Some(job) = name.strip_prefix("cache-use-") {
            self.read(
                source,
                name,
                Section::Cache,
                json_files(source, folder),
                |this, _, usage| this.add_cache(job, &usage),
            );
        } else if let Some(platform) = name.strip_prefix("verification-") {
            let file = folder.join(format!("{platform}.txt"));
            let text = source
                .read_text(&file)
                .with_context(|| format!("reading {}", file.display()));
            let text = text.map(|text| {
                verifications.insert(platform.to_owned(), text.trim().to_owned());
            });
            self.record(name, Section::Signing, &text);
        }
    }

    /// Reads each of the JSON `files` of an artifact with `add`.
    fn read<T: DeserializeOwned>(
        &mut self,
        source: &dyn ReadFileSystem,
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
            let read = read_json(source, &file).and_then(|value| add(self, stem(&file), value));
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
            let single = format!("oracle-{suite}");
            let prefix = format!("{single}-");
            let mut shards = BTreeSet::new();
            let mut total = None;
            for name in found.iter().filter(|name| name.starts_with(&prefix)) {
                let parsed = name
                    .strip_prefix(&prefix)
                    .and_then(|suffix| suffix.split_once("-of-"))
                    .and_then(|(index, count)| {
                        Some((index.parse::<u32>().ok()?, count.parse::<u32>().ok()?))
                    });
                let valid = parsed.filter(|&(index, count)| {
                    index > 0
                        && index <= count
                        && *name == format!("{prefix}{index}-of-{count}")
                        && total.is_none_or(|total| total == count)
                        && !found.contains(&single)
                });
                if let Some((index, count)) = valid {
                    total = Some(count);
                    shards.insert(index);
                } else {
                    let error = anyhow::anyhow!("invalid or inconsistent oracle shard name");
                    self.report_malformed(name, Section::Oracle, &error);
                    for artifact in self.artifacts.iter_mut().filter(|artifact| {
                        artifact.name == *name && artifact.section == Section::Oracle
                    }) {
                        artifact.status = ArtifactStatus::Malformed;
                    }
                }
            }
            let mut missing = |name: &str| {
                self.lacks(
                    Pipeline::Nightly,
                    Section::Oracle,
                    name,
                    (expected::ORACLE, jobs.get(expected::ORACLE)),
                    Status::Fail,
                );
            };
            if let Some(total) = total {
                // Report contiguous gaps without enumerating an untrusted shard count.
                let mut first = 1_u64;
                for next in shards
                    .into_iter()
                    .map(u64::from)
                    .chain([u64::from(total) + 1])
                {
                    if first < next {
                        let name = if first + 1 == next {
                            format!("{prefix}{first}-of-{total}")
                        } else {
                            format!("{prefix}{first}..{}-of-{total}", next - 1)
                        };
                        missing(&name);
                    }
                    first = next + 1;
                }
            } else if !found.contains(&single) {
                missing(&single);
            }
        }
    }

    fn read_binaries(
        &mut self,
        source: &dyn ReadFileSystem,
        artifact: &str,
        folder: &Path,
        platform: &str,
        profile: &'static str,
    ) {
        let mut result = Ok(());
        for name in ["vlie", "vlied"] {
            let files = [folder.join(name), folder.join(format!("{name}.exe"))];
            if let Some(bytes) = files.iter().find_map(|file| source.file_len(file)) {
                self.binaries.push(Binary {
                    platform: platform.to_owned(),
                    profile,
                    name,
                    bytes,
                });
            } else {
                result = Err(anyhow::anyhow!("it lacks `{name}`"));
            }
        }
        self.record(artifact, Section::Binaries, &result);
    }

    fn add_corpus(&mut self, language: &str, run: CorpusRun) -> Result<()> {
        let mut projects = run.projects;
        projects.retain(|project| !project.determinism);
        let names = |matches: fn(&CorpusProject) -> bool| -> Vec<String> {
            projects
                .iter()
                .filter(|project| matches(project))
                .map(|project| project.name.clone())
                .collect()
        };
        let sum = |value: fn(&CorpusProject) -> u64| checked_sum(projects.iter().map(value));
        anyhow::ensure!(
            projects.iter().all(|project| project.duration_secs >= 0.0),
            "negative corpus duration"
        );
        let duration_secs: f64 = projects.iter().map(|project| project.duration_secs).sum();
        anyhow::ensure!(duration_secs.is_finite(), "corpus duration overflow");
        let corpus = Corpus {
            language: language.to_owned(),
            projects: projects.len(),
            lines: sum(|project| project.lines)?,
            duration_secs,
            peak_rss_bytes: projects
                .iter()
                .map(|project| project.peak_rss_bytes)
                .max()
                .unwrap_or_default(),
            errors: sum(|project| project.counted)?,
            added: sum(|project| project.added)?,
            fixed: sum(|project| project.fixed)?,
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
        Ok(())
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
                    let total = counts.entry(verdict).or_default();
                    *total = total
                        .checked_add(count)
                        .context("oracle verdict count overflow")?;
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
    fn read_coverage(&mut self, source: &dyn ReadFileSystem, name: &str, folder: &Path) {
        let brief = source
            .read_text(&folder.join("brief.md"))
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

    /// Adds what the artifact `cache-use-<job>` says.
    fn add_cache(&mut self, job: &str, usage: &CacheFile) -> Result<()> {
        let counts = usage
            .stats
            .as_ref()
            .map(|stats| -> Result<_> {
                Ok((
                    checked_sum(stats.cache_hits.counts.values().copied())?,
                    checked_sum(stats.cache_misses.counts.values().copied())?,
                ))
            })
            .transpose()?;
        self.cache
            .get_or_insert_default()
            .compiler
            .push(CompilerCache {
                name: usage.name.clone().unwrap_or_else(|| job.to_owned()),
                hits: counts.map(|(hits, _)| hits),
                misses: counts.map(|(_, misses)| misses),
                bytes: usage.cache_size,
            });
        Ok(())
    }

    fn missing_cache(&mut self, job: &str) {
        self.cache
            .get_or_insert_default()
            .compiler
            .push(CompilerCache {
                name: job.to_owned(),
                hits: None,
                misses: None,
                bytes: None,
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

fn checked_sum(mut counts: impl Iterator<Item = u64>) -> Result<u64> {
    counts
        .try_fold(0_u64, |total, count| total.checked_add(count))
        .context("count overflow")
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
fn entries(source: &dyn ReadFileSystem, directory: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let context = || format!("reading {}", directory.display());
    let entries = match source.children(directory) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        entries => entries.with_context(context)?,
    };
    Ok(entries
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            Some((name, path))
        })
        .collect())
}

fn json_files(source: &dyn ReadFileSystem, directory: &Path) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = entries(source, directory)?.into_values().collect();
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

fn read_json<T: DeserializeOwned>(source: &dyn ReadFileSystem, file: &Path) -> Result<T> {
    let name = || {
        file.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let text = source
        .read_text(file)
        .with_context(|| format!("reading {}", name()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", name()))
}
