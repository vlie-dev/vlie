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
struct Outdated<'a> {
    drafts: Vec<(u64, &'a str)>,
    releases: Vec<(u64, &'a str)>,
    tags: Vec<&'a str>,
}

pub(crate) fn run(args: &PruneArgs) -> Result<()> {
    let github = GitHub::from_env()?;
    let releases = github.list("releases?per_page=100", None)?;
    let refs = github.list("git/matching-refs/tags/nightly-?per_page=100", None)?;
    let outdated = outdated(&releases, &refs, args.keep.into())?;
    // A release goes before its tag. A run that stops between the two leaves a
    // tag without a release, which the next run deletes.
    for (id, tag) in outdated.drafts.iter().chain(&outdated.releases) {
        println!("deleting the release {tag}");
        ensure!(is_nightly(tag), "{tag} is not a nightly build");
        if !args.dry_run {
            github.delete(&format!("releases/{id}"))?;
        }
    }
    for tag in &outdated.tags {
        println!("deleting the tag {tag}");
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

fn outdated<'a>(releases: &'a [Value], refs: &'a [Value], keep: usize) -> Result<Outdated<'a>> {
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn release(id: u64, tag: &str) -> Value {
        json!({"id": id, "tag_name": tag, "draft": false, "prerelease": true})
    }

    fn tag(name: &str) -> Value {
        json!({"ref": format!("refs/tags/{name}")})
    }

    #[test]
    fn the_newest_builds_stay_in_any_order_of_the_list() {
        let releases = [
            release(1, "nightly-20261229"),
            release(2, "nightly-20270101"),
            release(3, "nightly-20261231"),
            release(4, "nightly-20261130"),
        ];
        let refs = releases
            .iter()
            .map(|release| tag(release["tag_name"].as_str().unwrap()))
            .collect::<Vec<_>>();
        let outdated = outdated(&releases, &refs, 2).unwrap();
        assert_eq!(
            outdated.releases,
            [(1, "nightly-20261229"), (4, "nightly-20261130")]
        );
        assert_eq!(outdated.tags, ["nightly-20261229", "nightly-20261130"]);
    }

    #[test]
    fn no_other_release_or_tag_is_deleted_or_counted() {
        let names = [
            "v0.0.1",
            "v1.0.0-rc",
            "v20260101",
            "nightly",
            "nightly-",
            "nightly-2026010",
            "nightly-202601011",
            "nightly-20260101-v1",
            "nightly-2026010x",
            "nightly-v1.0.0",
            "nightly-2026-1-1",
            "xnightly-20260101",
            "Nightly-20260101",
            "nightly-20260101\n",
            "nightly-٢٠٢٦٠١٠١",
        ];
        let mut releases: Vec<Value> = (100..).zip(names).map(|(id, n)| release(id, n)).collect();
        let mut refs: Vec<Value> = names.iter().map(|name| tag(name)).collect();
        for (id, name) in [(1, "nightly-20261230"), (2, "nightly-20261231")] {
            releases.push(release(id, name));
            refs.push(tag(name));
        }
        assert_eq!(outdated(&releases, &refs, 2).unwrap(), Outdated::default());
        let outdated = outdated(&releases, &refs, 1).unwrap();
        assert_eq!(outdated.releases, [(1, "nightly-20261230")]);
        assert_eq!(outdated.tags, ["nightly-20261230"]);
    }

    #[test]
    fn too_few_builds_leave_everything() {
        let releases = [release(1, "nightly-20261230")];
        let refs = [tag("nightly-20250101"), tag("nightly-20261230")];
        assert_eq!(outdated(&releases, &refs, 7).unwrap(), Outdated::default());
        assert_eq!(outdated(&[], &refs, 7).unwrap(), Outdated::default());
    }

    #[test]
    fn a_tag_whose_release_is_gone_goes_once_it_is_old() {
        let releases = [
            release(1, "nightly-20261229"),
            release(2, "nightly-20261231"),
        ];
        let refs = [
            tag("nightly-20261228"),
            tag("nightly-20261229"),
            tag("nightly-20261230"),
            tag("nightly-20261231"),
        ];
        let outdated = outdated(&releases, &refs, 2).unwrap();
        assert!(outdated.releases.is_empty());
        assert_eq!(outdated.tags, ["nightly-20261228"]);
    }

    /// The draft of a stable release is somebody's work, and stays.
    #[test]
    fn the_draft_of_a_stopped_upload_goes_and_does_not_count() {
        let draft = |id: u64, tag: &str| {
            let mut draft = release(id, tag);
            draft["draft"] = json!(true);
            draft
        };
        let releases = [
            draft(3, "nightly-20270101"),
            draft(4, "v1.0.0"),
            release(1, "nightly-20261230"),
            release(2, "nightly-20261231"),
        ];
        for keep in [2, 7] {
            assert_eq!(
                outdated(&releases, &[], keep).unwrap(),
                Outdated {
                    drafts: vec![(3, "nightly-20270101")],
                    ..Outdated::default()
                }
            );
        }
    }
}
