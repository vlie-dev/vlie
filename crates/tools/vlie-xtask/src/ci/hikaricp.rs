// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci prepare-hikaricp`: the project that the determinism check
//! reads, with the model that a real sync captures.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Args;

use vlie_xtask_core::workspace::workspace_root;

/// What a prepared project has.
const PREPARED: &str = "tests/.cache/check-corpus/hikaricp/.vlie/project.json";
const ATTEMPTS: u32 = 3;
/// Sends the requests for Maven Central to its mirror.
const MIRROR: &str = "\
<settings>
  <mirrors>
    <mirror>
      <id>central-google</id>
      <mirrorOf>central</mirrorOf>
      <url>https://maven-central.storage-download.googleapis.com/maven2</url>
    </mirror>
  </mirrors>
</settings>
";

#[derive(Args)]
pub(crate) struct PrepareHikaricpArgs {
    /// The built `vlie-corpus`.
    #[arg(long, env = "VLIE_CORPUS")]
    corpus: PathBuf,
}

pub(crate) fn run(args: &PrepareHikaricpArgs) -> Result<()> {
    let root = workspace_root()?;
    if root.join(PREPARED).is_file() {
        println!("the project is prepared");
        return Ok(());
    }
    let settings = tempfile::Builder::new()
        .prefix("central-mirror-")
        .suffix(".xml")
        .tempfile()
        .context("creating the Maven settings")?;
    std::fs::write(settings.path(), MIRROR).context("writing the Maven settings")?;
    for attempt in 1..=ATTEMPTS {
        let mut command = command(&args.corpus, attempt, settings.path());
        let status = command
            .current_dir(&root)
            .status()
            .with_context(|| format!("running {}", args.corpus.display()))?;
        if status.success() && root.join(PREPARED).is_file() {
            return Ok(());
        }
        println!("::warning::attempt {attempt} of {ATTEMPTS} to prepare the project failed");
        if attempt < ATTEMPTS {
            std::thread::sleep(Duration::from_secs(u64::from(attempt) * 15));
        }
    }
    bail!("the project can't be prepared")
}

/// Central can limit a runner's address, so every attempt after the first asks
/// its mirror.
fn command(corpus: &Path, attempt: u32, settings: &Path) -> Command {
    let mut command = Command::new(corpus);
    command.args(["check-corpus", "--project", "hikaricp", "--prepare"]);
    if attempt > 1 {
        // Maven splits the variable at spaces and keeps quotes as they are.
        command.env("MAVEN_ARGS", format!("--settings={}", settings.display()));
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_attempt_asks_the_mirror() {
        let maven = |attempt| {
            let command = command(Path::new("corpus"), attempt, Path::new("/tmp/mirror.xml"));
            let mut variables = command.get_envs();
            variables
                .find_map(|(name, value)| (name == "MAVEN_ARGS").then(|| value.unwrap().to_owned()))
        };
        assert_eq!(maven(1), None);
        for attempt in [2, 3] {
            assert_eq!(maven(attempt).unwrap(), "--settings=/tmp/mirror.xml");
        }
    }
}
