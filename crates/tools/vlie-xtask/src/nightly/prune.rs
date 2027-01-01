// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly prune`: delete all but the newest nightly builds.
//!
//! The builds count, not their age, so a quiet week leaves as many to go back
//! to as a busy one. A draft is what a stopped upload left: nobody can install
//! it, and the next night has another tag, so it goes too. Nothing but a tag
//! `nightly-YYYYMMDD` is ever deleted.

use std::io::Write as _;
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::Value;

use super::is_nightly;
use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;

#[derive(Args)]
pub(crate) struct PruneArgs {
    /// How many of the newest builds stay.
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..))]
    keep: u8,
    /// List what a run would delete.
    #[arg(long)]
    dry_run: bool,
}

/// What to delete: drafts and releases by id with their tags, and the tags.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outdated<'a> {
    pub drafts: Vec<(u64, &'a str)>,
    pub releases: Vec<(u64, &'a str)>,
    pub tags: Vec<&'a str>,
}

pub(crate) fn run(args: &PruneArgs) -> Result<()> {
    let github = GitHub::from_env()?;
    let releases = github.list("releases?per_page=100", None)?;
    let refs = github.list("git/matching-refs/tags/nightly-?per_page=100", None)?;
    let outdated = outdated(&releases, &refs, args.keep.into())?;
    // A release goes before its tag. A run that stops between the two leaves a
    // tag without a release, which the next run deletes.
    for (id, tag) in outdated.drafts.iter().chain(&outdated.releases) {
        writeln!(std::io::stdout(), "deleting the release {tag}").expect("writing task output");
        ensure!(is_nightly(tag), "{tag} is not a nightly build");
        if !args.dry_run {
            github.delete(&format!("releases/{id}"))?;
        }
    }
    for tag in &outdated.tags {
        writeln!(std::io::stdout(), "deleting the tag {tag}").expect("writing task output");
        ensure!(is_nightly(tag), "{tag} is not a nightly build");
        if !args.dry_run {
            github.delete(&format!("git/refs/tags/{tag}"))?;
        }
    }
    actions::summary(&format!(
        "Nightly builds: the newest {} stay, and {} and {} unfinished ones went.",
        args.keep,
        outdated.releases.len(),
        outdated.drafts.len()
    ))
}

pub fn outdated<'a>(releases: &'a [Value], refs: &'a [Value], keep: usize) -> Result<Outdated<'a>> {
    let (mut drafts, mut nightly) = (Vec::new(), Vec::new());
    for release in releases {
        let tag = release["tag_name"]
            .as_str()
            .context("the tag of a release")?;
        if is_nightly(tag) {
            let is_draft = release["draft"].as_bool().context("a release's state")?;
            let builds = if is_draft { &mut drafts } else { &mut nightly };
            builds.push((release["id"].as_u64().context("the id of a release")?, tag));
        }
    }
    // The date in the tag sorts as text. The newest comes first.
    nightly.sort_by(|a, b| b.1.cmp(a.1));
    let Some(&(_, oldest)) = nightly.get(keep - 1) else {
        return Ok(Outdated {
            drafts,
            ..Outdated::default()
        });
    };
    Ok(Outdated {
        drafts,
        releases: nightly.split_off(keep),
        tags: refs
            .iter()
            .filter_map(|reference| reference["ref"].as_str()?.strip_prefix("refs/tags/"))
            .filter(|tag| is_nightly(tag) && *tag < oldest)
            .collect(),
    })
}

