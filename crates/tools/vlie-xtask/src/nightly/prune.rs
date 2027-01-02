// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly prune`: delete all but the newest nightly builds.
//!
//! The builds count, not their age, so a quiet week leaves as many to go back
//! to as a busy one. A draft is what a stopped upload left: nobody can install
//! it, and the next night has another tag, so it goes too. Nothing but a tag
//! `nightly-YYYYMMDD` is ever deleted.

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Write as _;

use super::is_nightly;
use vlie_xtask_core::actions;
use vlie_xtask_core::github::{GitHub, Transport};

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
    /// Unfinished release IDs and their tags.
    pub drafts: Vec<(u64, &'a str)>,
    /// Completed builds older than the retention limit.
    pub releases: Vec<(u64, &'a str)>,
    /// Existing refs selected for removal after their releases.
    pub tags: Vec<&'a str>,
}

pub(crate) fn run(args: &PruneArgs) -> Result<()> {
    let github = GitHub::from_env()?;
    let summary = prune(&github, args.keep.into(), args.dry_run)?;
    actions::summary(&summary)
}

/// Retires outdated releases before their tags. In dry-run mode only the
/// inventory is read and the proposed operations are reported.
///
/// # Errors
/// Returns an error when inventory, output, or deletion fails.
pub fn prune<T: Transport>(github: &GitHub<T>, keep: usize, dry_run: bool) -> Result<String> {
    let releases = github.list("releases?per_page=100", None)?;
    let refs = github.list("git/matching-refs/tags/nightly-?per_page=100", None)?;
    let outdated = outdated(&releases, &refs, keep)?;
    // A release goes before its tag. An older tag whose release is already
    // gone remains eligible for deletion on the next run.
    for (id, tag) in outdated.drafts.iter().chain(&outdated.releases) {
        writeln!(
            std::io::stdout(),
            "{} the release {tag}",
            if dry_run { "would delete" } else { "deleting" }
        )?;
        if !dry_run {
            github.delete(&format!("releases/{id}"))?;
        }
    }
    for tag in &outdated.tags {
        writeln!(
            std::io::stdout(),
            "{} the tag {tag}",
            if dry_run { "would delete" } else { "deleting" }
        )?;
        if !dry_run {
            github.delete(&format!("git/refs/tags/{tag}"))?;
        }
    }
    Ok(format!(
        "Nightly builds: the newest {} stay, and {} and {} unfinished ones {}.",
        keep,
        outdated.releases.len(),
        outdated.drafts.len(),
        if dry_run {
            "would be removed"
        } else {
            "were removed"
        },
    ))
}

/// Selects unfinished drafts, older complete builds and their existing tags.
///
/// # Errors
/// Refuses zero retention or ambiguous or malformed release identities.
pub fn outdated<'a>(releases: &'a [Value], refs: &'a [Value], keep: usize) -> Result<Outdated<'a>> {
    ensure!(keep > 0, "at least one nightly build must stay");
    let (mut drafts, mut nightly) = (Vec::new(), Vec::new());
    let mut ids = BTreeSet::new();
    let mut tags = BTreeSet::new();
    for release in releases {
        let tag = release["tag_name"]
            .as_str()
            .context("the tag of a release")?;
        let id = release["id"].as_u64().context("the id of a release")?;
        ensure!(ids.insert(id), "duplicate release id {id}");
        if is_nightly(tag) {
            ensure!(tags.insert(tag), "duplicate nightly release {tag}");
            let is_draft = release["draft"].as_bool().context("a release's state")?;
            let builds = if is_draft { &mut drafts } else { &mut nightly };
            builds.push((id, tag));
        }
    }
    // The date in the tag sorts as text. The newest comes first.
    nightly.sort_by(|a, b| b.1.cmp(a.1));
    let oldest = nightly.get(keep - 1).map(|&(_, tag)| tag);
    let draft_tags: BTreeSet<_> = drafts.iter().map(|&(_, tag)| tag).collect();
    let tags = refs
        .iter()
        .filter_map(|reference| reference["ref"].as_str()?.strip_prefix("refs/tags/"))
        .filter(|tag| {
            is_nightly(tag)
                && (draft_tags.contains(tag) || oldest.is_some_and(|oldest| *tag < oldest))
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .rev()
        .collect();
    let releases = if nightly.len() > keep {
        nightly.split_off(keep)
    } else {
        Vec::new()
    };
    Ok(Outdated {
        drafts,
        releases,
        tags,
    })
}
