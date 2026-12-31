// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release version policy shared by preparation and packaging.

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use semver::Version;
use serde::Deserialize;
use std::io::{self, Read};

#[derive(Args)]
pub(crate) struct VersionArgs {
    version: String,
    field: Field,
}

#[derive(Clone, ValueEnum)]
#[value(rename_all = "snake_case")]
enum Field {
    Numeric,
    Prerelease,
    Stage,
    NpmTag,
    /// The version a Debian or RPM package records.
    Package,
    #[value(name = "check-tags")]
    CheckTags,
    #[value(name = "check-milestone")]
    CheckMilestone,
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

/// The stage follows `~`, which `dpkg` and `rpm` order before the plain
/// numeric version. RPM allows no `-` in a version, so `pre-alpha` is
/// written `pre.alpha`.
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

pub(crate) fn run(args: &VersionArgs) -> Result<()> {
    let v = parse(&args.version)?;
    let prerelease = !v.pre.is_empty();
    match args.field {
        Field::Numeric => println!("{}", numeric(&v)),
        Field::Prerelease => println!("{prerelease}"),
        Field::Stage => println!("{}", if prerelease { v.pre.as_str() } else { "stable" }),
        Field::NpmTag => println!("{}", if prerelease { "next" } else { "latest" }),
        Field::Package => println!("{}", package(&v)),
        Field::CheckTags => {
            let mut input = String::new();
            io::stdin().read_to_string(&mut input)?;
            check_reuse(&v, &tagged(&input))?;
        }
        Field::CheckMilestone => {
            let mut input = String::new();
            io::stdin().read_to_string(&mut input)?;
            let pages: Vec<Vec<Milestone>> =
                serde_json::from_str(&input).context("parsing milestones JSON")?;
            check_milestone(&format!("v{v}"), &pages)?;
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
    fn only_the_matching_completed_milestone_is_accepted() {
        let closed = || Milestone {
            title: "v1.0.0".to_owned(),
            state: "closed".to_owned(),
            open_issues: 0,
        };
        let open_empty = || Milestone {
            title: "v1.0.0".to_owned(),
            state: "open".to_owned(),
            open_issues: 0,
        };
        let open_with_issues = || Milestone {
            title: "v1.0.0".to_owned(),
            state: "open".to_owned(),
            open_issues: 1,
        };
        let closed_with_issues = || Milestone {
            title: "v1.0.0".to_owned(),
            state: "closed".to_owned(),
            open_issues: 1,
        };
        let other = Milestone {
            title: "v2.0.0".to_owned(),
            state: "open".to_owned(),
            open_issues: 8,
        };

        check_milestone("v1.0.0", &[vec![other], vec![closed()]]).unwrap();
        for pages in [
            vec![vec![]],
            vec![vec![open_empty()]],
            vec![vec![open_with_issues()]],
            vec![vec![closed_with_issues()]],
            vec![vec![closed()], vec![closed()]],
        ] {
            assert!(check_milestone("v1.0.0", &pages).is_err());
        }
    }
}
