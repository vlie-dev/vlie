// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::fs;

    use serde_json::Value;

    use vlie_xtask_release::release::platforms::*;

    use vlie_xtask_core::workspace::workspace_root;

    fn matrix(workflow: &str, job: &str) -> Vec<Value> {
        let root = workspace_root().unwrap();
        let path = root.join(format!(".github/workflows/{workflow}.yml"));
        let parsed: Value = oneyaml::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        parsed["jobs"][job]["strategy"]["matrix"]["include"]
            .as_array()
            .unwrap()
            .clone()
    }

    #[test]
    fn the_workflows_build_and_package_these_platforms() {
        for (workflow, job) in [("release-build", "build"), ("release-prepare", "build")] {
            let rows = matrix(workflow, job);
            assert_eq!(rows.len(), PLATFORMS.len());
            for (row, platform) in rows.iter().zip(&PLATFORMS) {
                assert_eq!(row["platform"], platform.name, "{workflow}");
                assert_eq!(row["target"], platform.target, "{workflow}");
            }
        }
        let packaged = matrix("release-package", "package");
        assert_eq!(packaged.len(), PLATFORMS.len());
        for (row, platform) in packaged.iter().zip(&PLATFORMS) {
            assert_eq!(row["platform"], platform.name);
        }
    }

    #[test]
    fn each_package_is_attested_with_the_archive_it_bundles() {
        let rows = matrix("release", "sbom");
        assert_eq!(rows.len(), PLATFORMS.len());
        for platform in &PLATFORMS {
            let row = rows
                .iter()
                .find(|row| row["target"] == platform.vsix)
                .unwrap();
            assert_eq!(row["archive"], platform.name);
            assert_eq!(
                platform.archive("1.2.3"),
                format!(
                    "vlie-1.2.3-{}.{}",
                    platform.name,
                    row["ext"].as_str().unwrap()
                )
            );
        }
    }
}
