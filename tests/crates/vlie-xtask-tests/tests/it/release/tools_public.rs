// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use super::public_call::{public_call, public_child};

const SETUP: &str = "./.github/actions/setup-mise";
const WORKFLOW: &str = ".github/workflows/release-prepare.yml";

/// A repository with one release workflow, whose two legs install a JDK, and
/// with the lock file that `mise lock` writes for Temurin 27.
fn fixture(intel: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
    let workflows = root.join(".github/workflows");
    fs::create_dir_all(&workflows).unwrap();
    for name in [
        "release-acceptance",
        "release",
        "release-build",
        "release-package",
        "release-verify",
        "first-use",
        "release-publish",
    ] {
        fs::write(workflows.join(format!("{name}.yml")), "jobs: {}\n").unwrap();
    }
    let temurin = root.join("jdks/temurin");
    let zulu = root.join("jdks/zulu");
    for folder in [&temurin, &zulu] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(
        root.join(WORKFLOW),
        format!(
            "jobs:
  build:
    runs-on: ${{{{ matrix.runner }}}}
    strategy:
      matrix:
        include:
          - {{ platform: darwin-arm64, runner: macos-15, jdks: temurin }}
          - {{ platform: darwin-x64, runner: macos-15-intel, jdks: {intel} }}
    steps:
      - uses: {SETUP}
        with:
          tools: java maven
          directory: jdks/${{{{ matrix.jdks }}}}
"
        ),
    )
    .unwrap();
    fs::write(root.join("mise.toml"), "[tools]\nmaven = \"3.10.2\"\n").unwrap();
    let entry = |tool: &str, version: &str, platforms: &[&str]| {
        let mut text = format!(
            "[[tools.{tool}]]\nversion = \"{version}\"\nbackend = \"core:{tool}\"\nspecifiers = [\"{version}\"]\n"
        );
        for platform in platforms {
            text.push_str(&format!(
                "[tools.{tool}.\"platforms.{platform}\"]\nchecksum = \"sha256:00\"\nurl = \"https://example.invalid\"\n"
            ));
        }
        text
    };
    fs::write(
        root.join("mise.lock"),
        entry("maven", "3.10.2", &["macos-arm64", "macos-x64"]),
    )
    .unwrap();
    fs::write(
        temurin.join("mise.toml"),
        "[tools]\njava = \"temurin-27.0.1.1+4\"\n",
    )
    .unwrap();
    fs::write(
        temurin.join("mise.lock"),
        entry("java", "temurin-27.0.1.1+4", &["macos-arm64", "linux-x64"]),
    )
    .unwrap();
    fs::write(
        zulu.join("mise.toml"),
        "[tools]\njava = [\"zulu-27.30.201.0\", \"temurin-17.0.21.1+2\"]\n",
    )
    .unwrap();
    fs::write(
        zulu.join("mise.lock"),
        entry("java", "zulu-27.30.201.0", &["macos-x64"])
            + &entry("java", "temurin-17.0.21.1+2", &["macos-x64"]),
    )
    .unwrap();
    dir
}

fn problems(root: &Path) -> Vec<String> {
    let output = public_call(Some(root), &["release", "check-tools"]).unwrap();
    let errors: Vec<String> = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|line| line.strip_prefix("::error::"))
        .map(|line| {
            line.strip_prefix("release-prepare/build (darwin-x64): ")
                .or_else(|| line.strip_prefix("release-prepare/build (darwin-arm64): "))
                .unwrap_or(line)
                .to_owned()
        })
        .collect();
    assert_eq!(
        output.status == ExitCode::SUCCESS,
        errors.is_empty(),
        "{output:?}"
    );
    errors
}

/// The first run of the release of 0.0.5 stopped at this JDK after its tag.
#[test]
fn a_jdk_27_of_temurin_on_an_intel_mac_is_refused() {
    if public_child() {
        return;
    }
    let dir = fixture("temurin");
    let found = problems(dir.path());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("java temurin-27.0.1.1+4 has no build for macos-x64"),
        "{found:?}"
    );
    assert!(problems(fixture("zulu").path()).is_empty());
}

#[test]
fn a_tool_that_is_not_locked_or_not_checked_is_refused() {
    if public_child() {
        return;
    }
    let dir = fixture("zulu");
    let lock = dir.path().join("jdks/zulu/mise.lock");
    let text = fs::read_to_string(&lock).unwrap();
    fs::write(
        &lock,
        text.replace("temurin-17.0.21.1+2", "temurin-17.0.20+8"),
    )
    .unwrap();
    assert!(problems(dir.path())[0].contains("doesn't lock java temurin-17.0.21.1+2"));
    fs::write(&lock, text.replace("checksum = \"sha256:00\"\n", "")).unwrap();
    assert!(problems(dir.path())[0].contains("has no checksum"));
    fs::write(dir.path().join("mise.toml"), "[tools]\n").unwrap();
    assert!(
        problems(dir.path())
            .iter()
            .any(|problem| problem.ends_with("pins maven"))
    );
}

#[test]
fn a_job_can_name_one_of_the_pinned_versions() {
    if public_child() {
        return;
    }
    let dir = fixture("zulu");
    let path = dir.path().join(WORKFLOW);
    let workflow = fs::read_to_string(&path).unwrap();
    // Only the Intel job requests an individual pinned JDK version.
    let workflow = workflow.replace(
        "          - { platform: darwin-arm64, runner: macos-15, jdks: temurin }\n",
        "",
    );
    let named = workflow.replace("tools: java maven", "tools: java@temurin-17.0.21.1+2");
    fs::write(&path, &named).unwrap();
    assert!(problems(dir.path()).is_empty());
    fs::write(
        &path,
        named.replace("java@temurin-17.0.21.1+2", "java@temurin-21"),
    )
    .unwrap();
    let errors = problems(dir.path());
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].ends_with("doesn't pin java temurin-21"));
}

#[test]
fn only_values_of_the_matrix_are_resolved() {
    if public_child() {
        return;
    }
    let dir = fixture("zulu");
    let root = dir.path();
    let path = root.join(WORKFLOW);
    let workflow = fs::read_to_string(&path).unwrap();
    let workflow = workflow.replace(
        "          - { platform: darwin-x64, runner: macos-15-intel, jdks: zulu }\n",
        "",
    );
    // A pin exists only at the exactly resolved directory.
    let directory = root.join("a/macos-15/b");
    fs::create_dir_all(&directory).unwrap();
    for file in ["mise.toml", "mise.lock"] {
        fs::copy(root.join("jdks/temurin").join(file), directory.join(file)).unwrap();
    }
    let workflow = workflow.replace(
        "directory: jdks/${{ matrix.jdks }}",
        "directory: a/${{ matrix.runner }}/b",
    );
    fs::write(&path, &workflow).unwrap();
    assert!(problems(root).is_empty());
    for (old, value, message) in [
        (
            "a/${{ matrix.runner }}/b",
            "${{ matrix.other }}",
            "no matrix value",
        ),
        (
            "a/${{ matrix.runner }}/b",
            "${{ inputs.runner }}",
            "can't resolve",
        ),
        (
            "runner: macos-15,",
            "runner: ubuntu-latest,",
            "no platform is known for the runner ubuntu-latest",
        ),
    ] {
        fs::write(&path, workflow.replace(old, value)).unwrap();
        let errors = problems(root);
        assert!(
            errors.iter().any(|error| error.contains(message)),
            "{errors:?}"
        );
    }
}
