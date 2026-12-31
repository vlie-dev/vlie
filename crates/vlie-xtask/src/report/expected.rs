// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The artifacts that each pipeline has, and the jobs that make them.

use super::schema::{Pipeline, Section, Status};

/// An artifact that a pipeline has, unless the run didn't need its job.
pub(super) struct Expected {
    pub(super) section: Section,
    pub(super) artifact: &'static str,
    pub(super) job: &'static str,
    /// The kinds of benchmark records it holds.
    pub(super) kinds: &'static [&'static str],
    /// What its absence is: a missing figure fails the run.
    pub(super) severity: Status,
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
    details(
        Section::Binaries,
        "release-binaries-linux-arm64-glibc",
        "platforms",
    ),
    details(
        Section::Binaries,
        "release-binaries-darwin-x64",
        "platforms",
    ),
    details(
        Section::Binaries,
        "release-binaries-win32-arm64",
        "platforms",
    ),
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
    records(Section::Memory, "memory-budgets", "memory", &["memory"]),
    records(Section::FirstUse, "first-use-timings", "first-use", &[]),
];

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

/// The artifacts that a run of `pipeline` has.
pub(super) fn artifacts(pipeline: Pipeline) -> impl Iterator<Item = &'static Expected> {
    let parts: &[&[Expected]] = match pipeline {
        Pipeline::Ci => &[CI],
        Pipeline::Nightly => &[NIGHTLY],
        Pipeline::Prepare => &[PREPARE],
        Pipeline::Release => &[PREPARE, RELEASE],
    };
    parts.iter().copied().flatten()
}
