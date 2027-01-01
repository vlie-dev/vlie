// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

/// A repository with one release workflow, whose two legs install a JDK, and
/// with the lock file that `mise lock` writes for Temurin 27.
fn fixture(intel: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let temurin = root.join("jdks/temurin");
    let zulu = root.join("jdks/zulu");
    for folder in [&temurin, &zulu] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(
        root.join("workflow.yml"),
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
    let text = fs::read_to_string(root.join("workflow.yml")).unwrap();
    let workflow = oneyaml::from_str(&text).unwrap();
    workflow_installs("workflow", &workflow, Passes::default())
        .unwrap()
        .iter()
        .filter_map(|install| available(root, install).err())
        .map(|error| format!("{error:#}"))
        .collect()
}

/// The first run of the release of 0.0.5 stopped at this JDK after its tag.
#[test]
fn a_jdk_27_of_temurin_on_an_intel_mac_is_refused() {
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
    let dir = fixture("zulu");
    let install = |tool: &str| Install {
        job: String::new(),
        platform: "macos-x64",
        tool: tool.to_owned(),
        directory: "jdks/zulu".to_owned(),
    };
    available(dir.path(), &install("java@temurin-17.0.21.1+2")).unwrap();
    let error = available(dir.path(), &install("java@temurin-21")).unwrap_err();
    assert!(error.to_string().ends_with("doesn't pin java temurin-21"));
}

/// The same mistake in the workflow of this repository. Only a build that is
/// trained installs tools for it.
#[test]
fn each_release_job_of_this_repository_can_install_its_tools() {
    let root = workspace_root().unwrap();
    let elf = ["linux-x64-glibc", "linux-arm64-glibc", "linux-arm64-musl"];
    for (pgo, bolt) in [(false, false), (false, true), (true, false), (true, true)] {
        let installs = check(&root, Passes { pgo, bolt }).unwrap();
        for platform in &PLATFORMS {
            let job = format!("release-build/build ({})", platform.name);
            let mut tools: Vec<_> = installs
                .iter()
                .filter(|install| install.job == job)
                .map(|install| install.tool.as_str())
                .collect();
            tools.sort_unstable();
            let trained = pgo || bolt && elf.contains(&platform.name);
            let expected: &[&str] = if trained {
                &["gradle", "java", "maven"]
            } else {
                &[]
            };
            assert_eq!(tools, expected, "{job}, PGO {pgo}, BOLT {bolt}");
        }
    }
    let plain = check(&root, Passes::default()).unwrap();
    for (job, tool, directory) in [
        ("release-acceptance/editors", "neovim", "editors/neovim"),
        ("release-publish/npm-coc-vlie", "conda:vim", "editors/vim"),
    ] {
        assert!(
            plain.contains(&Install {
                job: job.to_owned(),
                platform: "linux-x64",
                tool: tool.to_owned(),
                directory: directory.to_owned(),
            }),
            "{job}: {plain:?}"
        );
    }
    let pgo = Passes {
        pgo: true,
        bolt: false,
    };
    let installs = check(&root, pgo).unwrap();
    let intel = installs
        .iter()
        .find(|install| install.tool == "java" && install.platform == "macos-x64")
        .unwrap();
    let mistake = Install {
        directory: "tests/toolchains/release".to_owned(),
        ..intel.clone()
    };
    assert!(available(&root, &mistake).is_err());
}

/// The training runs its builds on the JDK that the root `mise.toml` pins, or
/// on another vendor's build of its major version.
#[test]
fn the_training_jdks_follow_the_root_pin() {
    let root = workspace_root().unwrap();
    let pinned = pinned_jdks(&root).unwrap().remove(0);
    let first = |folder: &str| {
        pinned_jdks(&root.join("tests/toolchains").join(folder))
            .unwrap()
            .remove(0)
    };
    let major = |version: &str| version.split(['-', '.']).nth(1).map(str::to_owned).unwrap();
    assert_eq!(first("release"), pinned);
    assert_eq!(major(&first("release-macos-x64")), major(&pinned));
}

#[test]
fn only_values_of_the_matrix_are_resolved() {
    let row = serde_json::json!({"runner": "macos-15"});
    assert_eq!(
        resolve("a/${{ matrix.runner }}/b", &row).unwrap(),
        "a/macos-15/b"
    );
    assert!(resolve("${{ matrix.other }}", &row).is_err());
    assert!(resolve("${{ inputs.runner }}", &row).is_err());
    assert!(mise_platform("ubuntu-latest").is_err());
}
