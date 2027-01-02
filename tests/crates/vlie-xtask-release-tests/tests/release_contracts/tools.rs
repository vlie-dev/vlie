// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_release::release::tools::*;
use vlie_xtask_release::release::{passes::Passes, platforms::PLATFORMS};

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

use std::path::Path;
use vlie_test_mocks::xtask_effects::MemoryFileSystem;

fn install(tool: &str, directory: &str) -> Install {
    Install {
        job: "release/test".into(),
        platform: "linux-x64",
        tool: tool.into(),
        directory: directory.into(),
    }
}

#[test]
fn release_tools_use_nearest_pins_specific_versions_and_platform_downloads() {
    let mut files = MemoryFileSystem::default();
    let root = Path::new("repo");
    files.put_file(
        "repo/mise.toml",
        r#"[tools]
java = ["temurin-21", {version="temurin-25"}]
"npm:@scope/pkg" = "1.2"
"#,
    );
    files.put_file(
        "repo/mise.lock",
        r#"[[tools.java]]
version = "temurin-21.1"
specifiers = ["temurin-21"]
[tools.java.platforms.linux-x64]
url = "https://example.test/a"
checksum = "hash"
[[tools.java]]
version = "temurin-25"
[tools.java.platforms.macos-x64]
url = "https://example.test/b"
checksum = "hash"
[[tools."npm:@scope/pkg"]]
version = "1.2"
backend = "npm:@scope/pkg"
"#,
    );
    assert!(available_with(&files, root, &install("java@temurin-21", "tools/child")).is_ok());
    assert!(available_with(&files, root, &install("npm:@scope/pkg", ".")).is_ok());
    assert!(
        available_with(&files, root, &install("java", "."))
            .unwrap_err()
            .to_string()
            .contains("no build")
    );
    assert!(
        available_with(&files, root, &install("java@missing", "."))
            .unwrap_err()
            .to_string()
            .contains("doesn't pin")
    );
    assert!(
        available_with(&files, root, &install("java", "../outside"))
            .unwrap_err()
            .to_string()
            .contains("outside the workspace")
    );
    assert_eq!(
        pinned_jdks_with(&files, root).unwrap(),
        ["temurin-21", "temurin-25"]
    );
    files.put_file("repo/tools/mise.toml", "[tools]\njava='different'\n");
    files.put_file(
        "repo/tools/mise.lock",
        "[[tools.java]]\nversion='different'\nbackend='cargo:java'\n",
    );
    available_with(&files, root, &install("java", "tools/child")).unwrap();
    assert!(available_with(&files, root, &install("java@temurin-21", "tools/child")).is_err());
}

#[test]
fn release_tools_reject_invalid_pins_missing_locks_and_unchecked_downloads() {
    let root = Path::new("repo");
    let mut files = MemoryFileSystem::default();
    for value in ["[]", "1", "{os='linux'}", "[\"21\", 3]"] {
        files.put_file("repo/mise.toml", format!("[tools]\njava={value}\n"));
        assert!(pinned_jdks_with(&files, root).is_err());
        assert!(available_with(&files, root, &install("java", ".")).is_err());
    }
    files.put_file("repo/mise.toml", "[tools]\njava='21'\n");
    assert!(available_with(&files, root, &install("java", ".")).is_err());
    files.put_file("repo/mise.lock", "[[tools.java]]\nversion='other'\n");
    assert!(
        available_with(&files, root, &install("java", "."))
            .unwrap_err()
            .to_string()
            .contains("doesn't lock")
    );
    for field in ["url", "checksum"] {
        files.put_file(
            "repo/mise.lock",
            format!(
                "[[tools.java]]\nversion='21'\n[tools.java.platforms.linux-x64]\n{field}='value'\n"
            ),
        );
        assert!(
            available_with(&files, root, &install("java", "."))
                .unwrap_err()
                .to_string()
                .contains("has no")
        );
    }
}

fn workflow_fixture(workflow: &str) -> MemoryFileSystem {
    let mut files = MemoryFileSystem::default();
    for name in [
        "release-prepare",
        "release-acceptance",
        "release",
        "release-build",
        "release-package",
        "release-verify",
        "first-use",
        "release-publish",
    ] {
        files.put_file(
            format!("repo/.github/workflows/{name}.yml"),
            if name == "release-package" {
                workflow
            } else {
                "jobs: {}\n"
            },
        );
    }
    files.put_file("repo/mise.toml", "[tools]\nfoo='1'\n");
    files.put_file(
        "repo/mise.lock",
        "[[tools.foo]]\nversion='1'\nbackend='cargo:foo'\n",
    );
    files
}

#[test]
fn release_tool_workflow_checks_resolve_matrix_values_and_report_unsupported_jobs() {
    let workflow = r#"jobs:
  package:
    runs-on: ${{ matrix.runner }}
    strategy:
      matrix:
        runner: [ubuntu-24.04, macos-15]
    steps:
      - uses: ./.github/actions/setup-mise
        with:
          tools: foo
"#;
    let root = Path::new("repo");
    let mut files = workflow_fixture(workflow);
    let installs = check_with(&files, root, Passes::default()).unwrap();
    assert_eq!(
        installs
            .iter()
            .map(|install| install.platform)
            .collect::<Vec<_>>(),
        ["linux-x64", "macos-arm64"]
    );
    assert!(
        check_with(
            &files,
            root,
            Passes {
                pgo: true,
                bolt: false
            }
        )
        .unwrap_err()
        .to_string()
        .contains("installs no JDK")
    );
    for (changed, reason) in [
        (
            workflow.replace("matrix.runner", "matrix.missing"),
            "no matrix value",
        ),
        (
            workflow.replace("macos-15", "unknown-runner"),
            "no platform is known",
        ),
        (
            workflow.replace("matrix.runner", "inputs.runner"),
            "can't resolve",
        ),
        (workflow.replace("foo", "missing"), "pins missing"),
    ] {
        files.put_file("repo/.github/workflows/release-package.yml", changed);
        assert!(
            check_with(&files, root, Passes::default())
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
    }
    files.put_file("repo/.github/workflows/release-package.yml","jobs:\n  x:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: ./.github/actions/setup-editor\n        with:\n          editor: unknown\n");
    assert!(
        check_with(&files, root, Passes::default())
            .unwrap_err()
            .to_string()
            .contains("no pinned editor")
    );
}
