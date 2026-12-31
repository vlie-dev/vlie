// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads the artifacts of a run: one folder for each, with the artifact's name.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufReader, ErrorKind};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;

use super::inputs::{
    Budget, BuildInfoFile, CacheFile, Conditions, CorpusProject, CorpusRun, Figure, NeededJob,
    OracleRun, PgoTimes, Project, Record, Unit,
};
use super::performance::Measured;
use super::schema::{
    Artifact, ArtifactStatus, Attestation, Binary, BuildInfo, CacheUse, CompilerCache, Corpus,
    Count, Finding, Input, Job, Measurement, Oracle, PgoCompare, Pipeline, RepositoryCache,
    Section, Sections, Signing, Status, Trial,
};

/// The most seconds until the first correct diagnostic with filled caches
/// (`REQ-2043`).
const FIRST_USE_LIMIT: f64 = 60.0;
const FIRST_USE_PROJECTS: [&str; 3] = ["maven", "gradle", "android"];

/// An artifact that a pipeline has, unless the run didn't need its job.
struct Expected {
    section: Section,
    artifact: &'static str,
    job: &'static str,
    /// The kinds of benchmark records it holds.
    kinds: &'static [&'static str],
    /// What its absence is: a missing figure fails the run.
    severity: Status,
}

const fn records(
    section: Section,
    artifact: &'static str,
    job: &'static str,
    kinds: &'static [&'static str],
) -> Expected {
    Expected {
        section,
        artifact,
        job,
        kinds,
        severity: Status::Fail,
    }
}

const fn details(section: Section, artifact: &'static str, job: &'static str) -> Expected {
    Expected {
        section,
        artifact,
        job,
        kinds: &[],
        severity: Status::Warn,
    }
}

const CI: &[Expected] = &[details(Section::Binaries, "debug-binaries", "binaries")];

const NIGHTLY: &[Expected] = &[
    details(Section::Binaries, "release-binaries-Linux", "binaries"),
    details(Section::Binaries, "release-binaries-macOS", "binaries"),
    details(Section::Binaries, "release-binaries-Windows", "binaries"),
    details(Section::Corpus, "corpus-report-java", "corpora"),
    details(Section::Corpus, "corpus-report-kotlin", "corpora"),
    details(Section::Corpus, "corpus-report-mixed", "corpora"),
    records(
        Section::LspBudgets,
        "lsp-ubuntu-24.04-hikaricp",
        "lsp-budgets",
        &["lsp-gate"],
    ),
    records(
        Section::LspBudgets,
        "lsp-ubuntu-24.04-kittinunf-result",
        "lsp-budgets",
        &["lsp-gate"],
    ),
    records(
        Section::LspBudgets,
        "lsp-ubuntu-24.04-keystroke",
        "lsp-budgets",
        &["keystroke"],
    ),
    records(
        Section::References,
        "lsp-ubuntu-24.04-references",
        "lsp-budgets",
        &["references"],
    ),
    records(
        Section::KotlinProbes,
        "kotlin-probes-ubuntu-24.04-hamkrest",
        "kotlin-probes",
        &["check", "edit"],
    ),
    records(
        Section::KotlinProbes,
        "kotlin-probes-ubuntu-24.04-ktlint",
        "kotlin-probes",
        &["check", "edit"],
    ),
    records(
        Section::KotlinProbes,
        "kotlin-probes-ubuntu-24.04-retrofit",
        "kotlin-probes",
        &["check", "edit"],
    ),
    records(
        Section::Memory,
        "memory-budgets",
        "build-and-test",
        &["memory"],
    ),
    records(Section::FirstUse, "first-use-timings", "first-use", &[]),
];

/// The suites of the compiler oracle, each in one or more shards.
const ORACLE_SUITES: [&str; 3] = ["javac", "kotlin", "mixed"];

const PREPARE: &[Expected] = &[
    details(Section::Binaries, "binary-linux-x64-glibc", "build"),
    details(Section::Binaries, "binary-linux-arm64-glibc", "build"),
    details(Section::Binaries, "binary-linux-x64-musl", "build"),
    details(Section::Binaries, "binary-linux-arm64-musl", "build"),
    details(Section::Binaries, "binary-darwin-x64", "build"),
    details(Section::Binaries, "binary-darwin-arm64", "build"),
    details(Section::Binaries, "binary-win32-x64", "build"),
    details(Section::Binaries, "binary-win32-arm64", "build"),
];

/// What a release has besides the binaries.
const RELEASE: &[Expected] = &[
    details(Section::Signing, "verification-darwin-x64", "verify"),
    details(Section::Signing, "verification-darwin-arm64", "verify"),
    records(Section::FirstUse, "first-use-timings", "verify", &[]),
];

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
}

/// Reads the artifacts in `directory` of a run of `pipeline` with these `jobs`.
pub(super) fn gather(
    pipeline: Pipeline,
    directory: &Path,
    jobs: &BTreeMap<String, NeededJob>,
) -> Result<Gathered> {
    let gate = jobs.get("gate").and_then(|gate| gate.outputs.get("run"));
    let mut gathered = Gathered {
        idle: pipeline == Pipeline::Nightly && gate.is_some_and(|run| run == "false"),
        ..Gathered::default()
    };
    gathered.read_jobs(pipeline, jobs);
    let mut verifications = BTreeMap::new();
    let mut found = BTreeSet::new();
    for (name, folder) in entries(directory)? {
        if folder.is_dir() {
            gathered.read_artifact(pipeline, &name, &folder, &mut verifications)?;
            found.insert(name);
        }
    }
    gathered.check_signing(pipeline, &verifications);
    let expected: &[&[Expected]] = match pipeline {
        Pipeline::Ci => &[CI],
        Pipeline::Nightly => &[NIGHTLY],
        Pipeline::Prepare => &[PREPARE],
        Pipeline::Release => &[PREPARE, RELEASE],
    };
    for expected in expected.iter().copied().flatten() {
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
    Ok(gathered)
}

impl Gathered {
    fn read_jobs(&mut self, pipeline: Pipeline, jobs: &BTreeMap<String, NeededJob>) {
        for (name, job) in jobs {
            if !matches!(job.result.as_str(), "success" | "skipped") {
                let message = format!("{name} ended with {}", job.result);
                self.findings.push(Finding::fail(Section::Jobs, message));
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
    ) -> Result<()> {
        // The distribution has the build's identity as its name.
        let build_info = folder.join("build-info.json");
        if build_info.is_file() {
            let files = vec![build_info];
            self.read(name, Section::BuildInfo, files, Self::add_build_info);
        }
        if let Some(platform) = name.strip_prefix("binary-") {
            let profile = if pipeline == Pipeline::Release {
                "dist"
            } else {
                "debug"
            };
            self.read_binaries(name, folder, platform, profile)?;
        } else if let Some(system) = name.strip_prefix("release-binaries-") {
            self.read_binaries(name, folder, system, "release")?;
        } else if name == "debug-binaries" {
            self.read_binaries(name, folder, "Linux", "debug")?;
        } else if let Some(language) = name.strip_prefix("corpus-report-") {
            let files = vec![folder.join("report.json")];
            self.read(name, Section::Corpus, files, |this, _, run| {
                this.add_corpus(language, run);
                Ok(())
            });
        } else if name.starts_with("oracle-") && name != "oracle-binaries" {
            let mut files = json_files(folder)?;
            files.retain(|file| stem(file).starts_with("report-"));
            self.read(name, Section::Oracle, files, Self::add_oracle);
        } else if let Some(section) = benchmark_section(name) {
            let files = json_files(folder)?;
            self.read(name, section, files, |this, _, record| {
                this.add_record(name, section, record);
                Ok(())
            });
        } else if name == "first-use-timings" {
            let files = vec![folder.join("first-use.json")];
            self.read(name, Section::FirstUse, files, |this, _, trials| {
                this.add_first_use(trials);
                Ok(())
            });
        } else if name == "pgo-compare" {
            let files = json_files(folder)?;
            self.read(name, Section::PgoCompare, files, Self::add_pgo);
        } else if name.starts_with("cache-use") {
            let files = json_files(folder)?;
            self.read(name, Section::Cache, files, Self::add_cache);
        } else if let Some(platform) = name.strip_prefix("verification-") {
            let file = folder.join(format!("{platform}.txt"));
            let text = fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()));
            let text = text.map(|text| {
                verifications.insert(platform.to_owned(), text.trim().to_owned());
            });
            self.record(name, Section::Signing, text);
        }
        Ok(())
    }

    /// Reads each of the JSON `files` of an artifact with `add`.
    fn read<T: DeserializeOwned>(
        &mut self,
        artifact: &str,
        section: Section,
        files: Vec<PathBuf>,
        mut add: impl FnMut(&mut Self, &str, T) -> Result<()>,
    ) {
        if files.is_empty() {
            let error = anyhow::anyhow!("it holds no JSON file that the report reads");
            self.record(artifact, section, Err(error));
            return;
        }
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
        self.record(artifact, section, result);
    }

    /// Notes that an artifact was read, or why it couldn't be.
    fn record(&mut self, name: &str, section: Section, result: Result<()>) {
        let status = match &result {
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
        self.findings.push(Finding::fail(section, message));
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
            self.findings.push(Finding::new(severity, section, message));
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
                self.findings.push(Finding::fail(expected.section, message));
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
                        ("oracle", jobs.get("oracle")),
                        Status::Warn,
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
    ) -> Result<()> {
        let mut result = Ok(());
        for name in ["vlie", "vlied"] {
            let files = [folder.join(name), folder.join(format!("{name}.exe"))];
            if let Some(file) = files.iter().find(|file| file.is_file()) {
                let metadata = file
                    .metadata()
                    .with_context(|| format!("reading {}", file.display()))?;
                self.binaries.push(Binary {
                    platform: platform.to_owned(),
                    profile,
                    name,
                    bytes: metadata.len(),
                });
            } else {
                result = Err(anyhow::anyhow!("it lacks `{name}`"));
            }
        }
        self.record(artifact, Section::Binaries, result);
        Ok(())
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
                !project.crashed
                    && project.has_baseline
                    && (project.regressed || project.added > 0)
            }),
            without_baseline: names(|project| {
                !project.crashed && !project.has_baseline && project.counted > 0
            }),
            unsynced: names(|project| project.sync == "unsynced"),
        };
        for (projects, problem) in [
            (&corpus.crashed, "crashed"),
            (&corpus.regressed, "reported errors that the baseline lacks"),
            (&corpus.without_baseline, "reported errors and have no baseline"),
        ] {
            if !projects.is_empty() {
                let projects = projects.join(", ");
                let message = format!("{language} projects that {problem}: {projects}");
                self.findings.push(Finding::fail(Section::Corpus, message));
            }
        }
        self.sections.corpus.push(corpus);
    }

    fn add_oracle(&mut self, file: &str, run: OracleRun) -> Result<()> {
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
            counts = run.summary.context("it has neither `summary` nor `javac`")?;
            let failed = u64::try_from(run.failed_runs.len())?;
            counts.insert("failed_runs".to_owned(), failed);
            run.versions
                .iter()
                .map(|(compiler, version)| format!("{compiler} {version}"))
                .collect()
        };
        self.sections.oracle.push(Oracle {
            shard: file.trim_start_matches("report-").to_owned(),
            compilers,
            counts: counts
                .into_iter()
                .map(|(name, value)| Count { name, value })
                .collect(),
        });
        Ok(())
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
            record,
        });
    }

    /// The trials, and their budget as a record of the kind `first-use`. The
    /// trials don't say what machine they ran on, so no comparison uses them
    /// (`REQ-3920`).
    fn add_first_use(&mut self, trials: Vec<Trial>) {
        for project in FIRST_USE_PROJECTS {
            for cache in ["cold", "cached"] {
                let is_it = |trial: &&Trial| trial.project == project && trial.cache == cache;
                let problem: &str = match trials.iter().find(is_it) {
                    None => "wasn't measured",
                    Some(Trial { error: Some(error), .. }) => &format!("failed: {error}"),
                    Some(_) => continue,
                };
                let message = format!("the {cache} first use of {project} {problem}");
                self.findings.push(Finding::fail(Section::FirstUse, message));
            }
        }
        let projects = trials
            .iter()
            .filter(|trial| trial.cache == "cached")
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
        self.measured.push(Measured {
            artifact: "first-use-timings".to_owned(),
            section: Section::FirstUse,
            record: Record {
                kind: "first-use".to_owned(),
                label: "first-use".to_owned(),
                gated: true,
                conditions: Conditions::default(),
                projects,
            },
        });
        self.sections.first_use = trials;
    }

    fn add_pgo(&mut self, _file: &str, times: PgoTimes) -> Result<()> {
        anyhow::ensure!(times.baseline_ms > 0.0, "the baseline took no time");
        let ratio = times.optimized_ms / times.baseline_ms;
        if ratio >= 1.0 {
            let message = format!(
                "the optimized build for {} takes {ratio:.3} of the plain one's time",
                times.platform
            );
            self.findings
                .push(Finding::warn(Section::PgoCompare, message));
        }
        self.sections.pgo_compare.push(PgoCompare {
            platform: times.platform,
            runs: times.runs,
            baseline_ms: times.baseline_ms,
            optimized_ms: times.optimized_ms,
            ratio,
        });
        Ok(())
    }

    fn add_cache(&mut self, file: &str, usage: CacheFile) -> Result<()> {
        let cache = self.cache.get_or_insert_default();
        match usage {
            CacheFile::Compiler { stats, cache_size } => cache.compiler.push(CompilerCache {
                name: file.to_owned(),
                hits: stats.cache_hits.counts.values().sum(),
                misses: stats.cache_misses.counts.values().sum(),
                bytes: cache_size,
            }),
            CacheFile::Repository {
                active_caches_size_in_bytes,
                active_caches_count,
            } => {
                cache.repository = Some(RepositoryCache {
                    caches: active_caches_count,
                    bytes: active_caches_size_in_bytes,
                });
            }
        }
        Ok(())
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
