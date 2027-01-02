// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release version policy shared by preparation and packaging.

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use semver::Version;
use serde::Deserialize;

/// Arguments for `cargo xtask release-version`.
#[derive(Args)]
pub struct VersionArgs {
    version: String,
    field: Field,
}

#[derive(Clone, ValueEnum)]
enum Field {
    Numeric,
    Prerelease,
}

#[derive(Deserialize)]
pub struct Milestone {
    pub title: String,
    pub state: String,
    pub open_issues: u64,
}

/// Requires the uniquely named milestone to be closed with no open issues.
///
/// # Errors
/// The milestone is absent, duplicated, open, or incomplete.
pub fn check_milestone(tag: &str, pages: &[Vec<Milestone>]) -> Result<()> {
    let matches: Vec<&Milestone> = pages
        .iter()
        .flatten()
        .filter(|item| item.title == tag)
        .collect();
    ensure!(
        matches.len() == 1,
        "Expected one milestone named {tag}, found {}",
        matches.len()
    );
    ensure!(
        matches[0].state == "closed",
        "Milestone {tag} is not closed (state: {})",
        matches[0].state
    );
    ensure!(
        matches[0].open_issues == 0,
        "Milestone {tag} has open issues"
    );
    Ok(())
}

/// Whether the release policy allows the stage of `v`.
pub fn is_release(v: &Version) -> bool {
    v.build.is_empty() && matches!(v.pre.as_str(), "" | "pre-alpha" | "alpha" | "beta" | "rc")
}

/// Parses a release version under the project stage policy.
///
/// # Errors
/// The version is malformed or its release stage is unsupported.
pub fn parse(text: &str) -> Result<Version> {
    Version::parse(text)
        .ok()
        .filter(is_release)
        .with_context(|| format!("Invalid release version: {text}"))
}

pub fn numeric(v: &Version) -> String {
    format!("{}.{}.{}", v.major, v.minor, v.patch)
}

/// The version a Debian or RPM package records. The stage follows `~`, which
/// `dpkg` and `rpm` order before the plain numeric version. RPM allows no `-`
/// in a version, so `pre-alpha` is written `pre.alpha`.
pub fn package(v: &Version) -> String {
    if v.pre.is_empty() {
        numeric(v)
    } else {
        format!("{}~{}", numeric(v), v.pre.as_str().replace('-', "."))
    }
}

pub fn numbers(v: &Version) -> (u64, u64, u64) {
    (v.major, v.minor, v.patch)
}

/// The version of each tag in `text`, one that the policy refuses included.
pub fn tagged(text: &str) -> Vec<Version> {
    text.lines()
        .filter_map(|line| Version::parse(line.trim().strip_prefix('v')?).ok())
        .collect()
}

/// Rejects a numeric version used by any previous tag.
///
/// # Errors
/// A tag already has the same numeric version.
pub fn check_reuse(v: &Version, tagged: &[Version]) -> Result<()> {
    for old in tagged {
        ensure!(
            numbers(v) != numbers(old),
            "Release version {v} reuses numeric version {old}"
        );
    }
    Ok(())
}

/// Prints the requested field of a release version string.
///
/// # Errors
///
/// The version is invalid or writing the field fails.
pub fn run(args: &VersionArgs) -> Result<()> {
    write_field(args, &mut std::io::stdout())
}

/// Renders the parsed command's requested release field to its output sink.
///
/// # Errors
///
/// The version is invalid or writing the field fails.
pub fn write_field(args: &VersionArgs, out: &mut impl std::io::Write) -> Result<()> {
    let v = parse(&args.version)?;
    match args.field {
        Field::Numeric => writeln!(out, "{}", numeric(&v))?,
        Field::Prerelease => writeln!(out, "{}", !v.pre.is_empty())?,
    }
    Ok(())
}
