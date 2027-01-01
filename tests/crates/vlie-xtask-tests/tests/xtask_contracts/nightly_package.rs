// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::BTreeSet;

    use serde_json::Value;

    use std::fs;
    use vlie_xtask::nightly::package::*;
    use vlie_xtask_core::workspace::workspace_root;
    use vlie_xtask_release::release::{
        checksums::{self, SUMS},
        platforms::Platform,
    };

    fn workflow(name: &str) -> Value {
        let root = workspace_root().unwrap();
        let path = root.join(format!(".github/workflows/{name}.yml"));
        oneyaml::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    fn matrix(workflow: &Value, job: &str) -> Vec<Value> {
        workflow["jobs"][job]["strategy"]["matrix"]["include"]
            .as_array()
            .unwrap()
            .clone()
    }

    #[test]
    fn the_build_id_has_the_date_and_the_commit() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            build_id("20261231", commit).unwrap(),
            "nightly+20261231.g0123456789ab"
        );
        for commit in ["", "0123456789ab", &format!("g{}", &commit[1..])] {
            assert!(build_id("20261231", commit).is_err(), "{commit}");
        }
    }

    #[test]
    fn the_version_is_that_of_the_workspace() {
        let manifest = "[package]\nname = \"vlie\"\n[workspace.package]\nversion = \"1.2.3\"\n";
        assert_eq!(version(manifest).unwrap(), "1.2.3");
        assert!(version("[package]\nversion = \"1.2.3\"\n").is_err());
    }

    /// An installer refuses a list with two archives for its platform.
    #[test]
    fn a_platform_has_one_archive() {
        let platforms: BTreeSet<&str> = BUILDS.iter().map(|(_, platform)| *platform).collect();
        assert_eq!(platforms.len(), BUILDS.len());
        for platform in platforms {
            Platform::find(platform).unwrap();
        }
    }

    /// The runner decides which systems a binary starts on, so the nightly
    /// builds use those of a release.
    #[test]
    fn the_workflows_build_what_is_packaged() {
        let release = matrix(&workflow("release-build"), "build");
        let platforms = matrix(&workflow("platforms"), "release-build");
        assert_eq!(platforms.len(), 3);
        for (row, (build, platform)) in platforms.iter().zip(&BUILDS[3..]) {
            assert_eq!(row["platform"], *build);
            assert_eq!(row["platform"], *platform);
            // A release also names what its optimization passes need.
            assert!(
                release.iter().any(|other| {
                    ["platform", "target", "runner"]
                        .iter()
                        .all(|field| other[field] == row[field])
                }),
                "{row}"
            );
        }
        let nightly = workflow("nightly");
        assert_eq!(nightly["jobs"]["binaries"]["with"]["release"], "all");
    }

    #[test]
    fn every_file_is_listed_the_way_the_installers_read() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.zip", "a.tar.gz"] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        write_sums(dir.path()).unwrap();
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(
            fs::read_to_string(dir.path().join(SUMS)).unwrap(),
            format!("{empty}  a.tar.gz\n{empty}  b.zip\n")
        );
        checksums::check(dir.path()).unwrap();
    }
}
