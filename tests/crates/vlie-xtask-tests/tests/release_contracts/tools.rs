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
