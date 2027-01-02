// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci prepare-hikaricp`: the project that the determinism check
//! reads, with the model that a real sync captures.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::Args;
use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem, effects::FileSystem};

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
    let mut files = OsFiles;
    if files.file_len(&root.join(PREPARED)).is_some() {
        writeln!(std::io::stdout(), "the project is prepared")?;
        return Ok(());
    }
    let settings = tempfile::Builder::new()
        .prefix("central-mirror-")
        .suffix(".xml")
        .tempfile()
        .context("creating the Maven settings")?;
    prepare(
        &mut files,
        &root,
        &args.corpus,
        settings.path(),
        |_, command| {
            command
                .status()
                .map(|status| status.success())
                .map_err(Into::into)
        },
        std::thread::sleep,
    )
}

/// Prepares the model through the filesystem, process, and wait operations.
/// A successful process is insufficient unless the expected model also exists.
///
/// # Errors
/// Returns an error on filesystem, process, or output failure or exhausted retries.
pub fn prepare(
    files: &mut dyn FileSystem,
    root: &Path,
    corpus: &Path,
    settings: &Path,
    mut run: impl FnMut(&mut dyn FileSystem, &mut Command) -> Result<bool>,
    mut pause: impl FnMut(Duration),
) -> Result<()> {
    let prepared = root.join(PREPARED);
    if files.file_len(&prepared).is_some() {
        return Ok(());
    }
    files
        .write(settings, MIRROR.as_bytes())
        .context("writing the Maven settings")?;
    for attempt in 1..=ATTEMPTS {
        let mut command = command(corpus, attempt, settings);
        command.current_dir(root);
        let success =
            run(files, &mut command).with_context(|| format!("running {}", corpus.display()))?;
        if success && files.file_len(&prepared).is_some() {
            return Ok(());
        }
        writeln!(
            std::io::stdout(),
            "::warning::attempt {attempt} of {ATTEMPTS} to prepare the project failed"
        )?;
        if attempt < ATTEMPTS {
            pause(Duration::from_secs(u64::from(attempt) * 15));
        }
    }
    bail!("the project can't be prepared")
}

/// Central can limit a runner's address, so every attempt after the first asks
/// its mirror.
pub fn command(corpus: &Path, attempt: u32, settings: &Path) -> Command {
    let mut command = Command::new(corpus);
    command.args(["check-corpus", "--project", "hikaricp", "--prepare"]);
    if attempt > 1 {
        // Maven splits the variable at spaces and keeps quotes as they are.
        command.env("MAVEN_ARGS", format!("--settings={}", settings.display()));
    }
    command
}
