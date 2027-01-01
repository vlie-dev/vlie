// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release version policy shared by preparation and packaging.

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use semver::Version;
use serde::Deserialize;
use std::io::Write as _;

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
pub(crate) struct Milestone {
    pub(crate) title: String,
    pub(crate) state: String,
    pub(crate) open_issues: u64,
}

pub(crate) fn check_milestone(tag: &str, pages: &[Vec<Milestone>]) -> Result<()> {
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
pub(super) fn is_release(v: &Version) -> bool {
    v.build.is_empty() && matches!(v.pre.as_str(), "" | "pre-alpha" | "alpha" | "beta" | "rc")
}

pub(super) fn parse(text: &str) -> Result<Version> {
    Version::parse(text)
        .ok()
        .filter(is_release)
        .with_context(|| format!("Invalid release version: {text}"))
}

pub(super) fn numeric(v: &Version) -> String {
    format!("{}.{}.{}", v.major, v.minor, v.patch)
}

/// The version a Debian or RPM package records. The stage follows `~`, which
/// `dpkg` and `rpm` order before the plain numeric version. RPM allows no `-`
/// in a version, so `pre-alpha` is written `pre.alpha`.
pub(super) fn package(v: &Version) -> String {
    if v.pre.is_empty() {
        numeric(v)
    } else {
        format!("{}~{}", numeric(v), v.pre.as_str().replace('-', "."))
    }
}

pub(super) fn numbers(v: &Version) -> (u64, u64, u64) {
    (v.major, v.minor, v.patch)
}

/// The version of each tag in `text`, one that the policy refuses included.
pub(super) fn tagged(text: &str) -> Vec<Version> {
    text.lines()
        .filter_map(|line| Version::parse(line.trim().strip_prefix('v')?).ok())
        .collect()
}

pub(super) fn check_reuse(v: &Version, tagged: &[Version]) -> Result<()> {
    for old in tagged {
        ensure!(
            numbers(v) != numbers(old),
            "Release version {v} reuses numeric version {old}"
        );
    }
    Ok(())
}

/// Prints the requested field of a release version string.
pub fn run(args: &VersionArgs) -> Result<()> {
    let v = parse(&args.version)?;
    match args.field {
        Field::Numeric => {
            let _ = writeln!(std::io::stdout(), "{}", numeric(&v));
        }
        Field::Prerelease => {
            let _ = writeln!(std::io::stdout(), "{}", !v.pre.is_empty());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_metadata() {
        for text in [
            "0.0.2-pre-alpha",
            "0.1.0-alpha",
            "0.1.1-alpha",
            "0.22.0-beta",
            "0.23.0-rc",
            "1.0.0",
        ] {
            let v = parse(text).unwrap();
            assert_eq!(v.to_string(), text);
            assert_eq!(numeric(&v), text.split('-').next().unwrap());
        }
        assert_eq!(package(&parse("1.0.0").unwrap()), "1.0.0");
        assert_eq!(
            package(&parse("0.0.2-pre-alpha").unwrap()),
            "0.0.2~pre.alpha"
        );
        assert!(parse("1.0.0-rc").unwrap() < parse("1.0.0").unwrap());
        assert!(parse("0.1.0-alpha.2").is_err());
    }

    #[test]
    fn a_tagged_number_is_not_released_again() {
        let version = parse("0.0.2-pre-alpha").unwrap();
        for (tags, free) in [
            ("v0.0.2\n", false),
            ("v0.0.2-pre-alpha\n", false),
            // Tags outside the release policy hold the number as well.
            ("v0.0.2-rc.1\n", false),
            ("v0.0.2+build.7\n", false),
            ("v0.0.1\nunrelated\n", true),
        ] {
            let result = check_reuse(&version, &tagged(tags));
            assert_eq!(result.is_ok(), free, "{tags:?}");
            if let Err(error) = result {
                assert!(error.to_string().contains("reuses numeric version"));
            }
        }
    }

    #[test]
    fn only_the_matching_completed_milestone_is_accepted() {
        let milestone = |title: &str, state: &str, open_issues: u64| Milestone {
            title: title.to_owned(),
            state: state.to_owned(),
            open_issues,
        };
        let closed = || milestone("v1.0.0", "closed", 0);

        let other = milestone("v2.0.0", "open", 8);
        check_milestone("v1.0.0", &[vec![other], vec![closed()]]).unwrap();
        for (pages, message) in [
            (vec![vec![]], "Expected one milestone named v1.0.0, found 0"),
            (
                vec![vec![milestone("v2.0.0", "closed", 0)]],
                "Expected one milestone named v1.0.0, found 0",
            ),
            (
                vec![vec![milestone("v1.0.0", "open", 0)]],
                "Milestone v1.0.0 is not closed (state: open)",
            ),
            (
                vec![vec![milestone("v1.0.0", "closed", 1)]],
                "Milestone v1.0.0 has open issues",
            ),
            (
                vec![vec![closed()], vec![closed()]],
                "Expected one milestone named v1.0.0, found 2",
            ),
        ] {
            let error = check_milestone("v1.0.0", &pages).unwrap_err();
            assert_eq!(error.to_string(), message);
        }
    }
}
