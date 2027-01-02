// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly decide`: whether the build of this run is published.
//!
//! It is when every part outside [`MAY_FAIL`] passed, and the report has no
//! failure but those of the parts in it. A commit that failed runs
//! again the next night, and is still published once: its builds would push
//! those of other commits out of the few that are kept.

use anyhow::Result;
use clap::Args;
use serde_json::Value;

use super::is_nightly;
use super::parts::{self, Failures, MAY_FAIL};
use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;

#[derive(Args)]
pub(crate) struct DecideArgs {
    /// The `needs` context of the job as JSON, with every part and the report.
    #[arg(long, env = "NEEDS_JSON", hide_env_values = true)]
    needs: String,
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
}

/// Sets the outputs `publish` and `failed`, the failures for the text of the
/// release.
pub(crate) fn run(args: &DecideArgs) -> Result<()> {
    let decision = decide(&args.needs, &args.commit, || {
        let github = GitHub::from_env()?;
        let tags = github.list("git/matching-refs/tags/nightly-?per_page=100", None)?;
        let releases = github.list("releases?per_page=100", None)?;
        Ok((tags, releases))
    })?;
    actions::output("publish", &decision.publish.to_string())?;
    actions::output("failed", &decision.failed)?;
    actions::summary(&decision.summary)
}

/// Workflow values for a publication decision.
pub struct Decision {
    pub publish: bool,
    pub failed: String,
    pub summary: String,
}

/// Only looks up releases when every required part passed.
pub fn decide(
    needs: &str,
    commit: &str,
    inventory: impl FnOnce() -> Result<(Vec<Value>, Vec<Value>)>,
) -> Result<Decision> {
    let failures = parts::failures(needs)?;
    if let Some(reason) = refusal(&failures, MAY_FAIL) {
        return Ok(Decision {
            publish: false,
            failed: String::new(),
            summary: reason,
        });
    }
    let (tags, releases) = inventory()?;
    if let Some(tag) = published(commit, &tags, &releases) {
        return Ok(Decision {
            publish: false,
            failed: String::new(),
            summary: format!("{commit} is published as {tag} already."),
        });
    }
    Ok(Decision {
        publish: true,
        failed: parts::to_line(&failures),
        summary: approval(&failures),
    })
}

/// Why the failures stop the publication, if they do.
pub fn refusal(failures: &Failures, may_fail: &[&str]) -> Option<String> {
    let blocking = parts::blocking(failures, may_fail);
    (!blocking.is_empty()).then(|| {
        format!(
            "No nightly build is published, as these parts didn't pass: {}.",
            blocking.join(", ")
        )
    })
}

fn approval(failures: &Failures) -> String {
    if failures.is_empty() {
        return "Every part passed, and the nightly build is published.".to_owned();
    }
    let names: Vec<_> = failures.keys().map(String::as_str).collect();
    format!(
        "The nightly build is published, although these parts didn't pass: {}.",
        names.join(", ")
    )
}

/// The nightly build that `commit` is published as.
pub fn published<'a>(commit: &str, tags: &'a [Value], releases: &[Value]) -> Option<&'a str> {
    tags.iter()
        .filter(|tag| tag["object"]["sha"] == commit)
        .filter_map(|tag| tag["ref"].as_str()?.strip_prefix("refs/tags/"))
        .filter(|tag| is_nightly(tag))
        .find(|tag| {
            releases
                .iter()
                .any(|release| release["tag_name"] == *tag && release["draft"] == false)
        })
}
