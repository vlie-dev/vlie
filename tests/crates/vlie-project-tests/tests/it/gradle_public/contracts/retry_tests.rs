// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_sync_gradle::retry::{discover_gradle_installations_under, newest_gradle_8};

#[test]
fn installed_gradle_versions_match_wrapper_distribution_versions() {
    for (name, expected) in [
        ("8.14.6", Some((GradleRelease::new(8, 14), 6))),
        ("gradle-9.1.0-rc-2", Some((GradleRelease::new(9, 1), 0))),
        ("9.1.0-rc-2", Some((GradleRelease::new(9, 1), 0))),
        ("gradle-8.14.6", Some((GradleRelease::new(8, 14), 6))),
        ("gradle-gradle-9.1.0", None),
        ("gradle-6.0.invalid", None),
        ("gradle-6.0.1.2", None),
        ("gradle-4294967296.0", None),
    ] {
        assert_eq!(GradleRelease::parse_version(name), expected, "{name}");
    }
    assert_eq!(
        GradleRelease::from_distribution("gradle-gradle-9.1.0-bin.zip"),
        None
    );
    assert_eq!(GradleRelease::from_distribution("9.1.0-bin.zip"), None);
}

#[test]
fn discovers_only_completed_wrapper_distributions_and_chooses_newest_gradle_8() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mise = tmp.path().join("mise");
    let gradle = tmp.path().join("gradle");
    let binary = if cfg!(windows) {
        "gradle.bat"
    } else {
        "gradle"
    };
    let install = |dir: &Path| {
        let bin = dir.join("bin").join(binary);
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(&bin, "").unwrap();
        bin
    };
    install(&mise.join("installs/gradle/8.6"));
    install(&mise.join("installs/gradle/9.1"));
    let completed = gradle.join("wrapper/dists/gradle-8.14.6-bin/hash");
    let expected = install(&completed.join("gradle-8.14.6"))
        .canonicalize()
        .unwrap();
    std::fs::write(completed.join("gradle-8.14.6-bin.zip.ok"), "").unwrap();
    let incomplete = gradle.join("wrapper/dists/gradle-8.15-bin/hash");
    install(&incomplete.join("gradle-8.15"));
    let found = discover_gradle_installations_under(&mise, &gradle);
    assert_eq!(found.len(), 3);
    assert_eq!(newest_gradle_8(&found).unwrap().binary, expected);
}
