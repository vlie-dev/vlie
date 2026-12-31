// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workflow steps that hand a build to the installers.

use std::fs;
use std::process::Command;

use anyhow::{Context as _, Result};
use serde_json::Value;
use vlie_test_support::write_executable;

use crate::support::{prepend_path, workflow};

/// The script of the step of `job` that has the name.
fn script(file: &str, job: &str, name: &str) -> Result<String> {
    let parsed: Value = oneyaml::from_str(&workflow(file)?)?;
    let steps = parsed["jobs"][job]["steps"].as_array().context("steps")?;
    let step = steps.iter().find(|step| step["name"] == name);
    let run = step.and_then(|step| step["run"].as_str());
    Ok(run
        .with_context(|| format!("{file}/{job}: {name}"))?
        .to_owned())
}

/// `docker run` downloads an image that is missing, with no time limit and no
/// second attempt.
#[test]
fn the_image_of_the_musl_installer_is_pulled_first() -> Result<()> {
    let run = script(
        "release-publish",
        "verify-installers",
        "Verify the musl installer on Alpine",
    )?;
    let run = run.replace("\\\n", " ");
    let words: Vec<_> = run.split_whitespace().collect();
    let after = |word: &str| {
        let at = words.iter().position(|found| *found == word)?;
        Some((at, *words.get(at + 1)?))
    };
    let (pulled_at, pulled) = after("pull").context("no image is pulled")?;
    let (used_at, used) = after("--container").context("no container")?;
    assert!(pulled_at < used_at);
    assert_eq!(pulled, used);
    assert!(used.contains("@sha256:"), "{used}");
    assert!(run.contains("tools/attempt.sh \"Alpine image\"  "), "{run}");
    Ok(())
}

/// The version comes from the name of the one archive for Linux.
#[test]
fn first_use_measures_the_one_archive_for_linux() -> Result<()> {
    let run = script("first-use", "acceptance", "Measure first use")?;
    for (names, version) in [
        (
            &["vlie-1.2.3-rc-linux-x64-glibc.tar.gz", "SHA256SUMS"][..],
            Some("1.2.3-rc"),
        ),
        (&["vlie-1.2.3-darwin-x64.tar.gz"], None),
        (
            &[
                "vlie-1.2.3-linux-x64-glibc.tar.gz",
                "vlie-1.2.4-linux-x64-glibc.tar.gz",
            ],
            None,
        ),
    ] {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        fs::create_dir(root.join("dist"))?;
        for name in names {
            fs::write(root.join("dist").join(name), "")?;
        }
        let bin = root.join("bin");
        fs::create_dir(&bin)?;
        write_executable(bin.join("mise"), "#!/bin/sh\necho \"mise $*\"\n")?;
        let output = Command::new("bash")
            .args(["-e", "-c", &run])
            .current_dir(root)
            .env("PATH", prepend_path(&bin)?)
            .env("VLIE_XTASK", "xtask")
            .env("RUNNER_TEMP", root)
            .output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Some(version) = version {
            assert!(output.status.success(), "{stdout}");
            let expected = format!("xtask release-first-use dist {version} ");
            assert!(stdout.contains(&expected), "{stdout}");
        } else {
            assert!(!output.status.success(), "{names:?}: {stdout}");
            assert!(stdout.contains("::error::expected one archive"), "{stdout}");
            assert!(!stdout.contains("release-first-use"), "{stdout}");
        }
    }
    Ok(())
}
