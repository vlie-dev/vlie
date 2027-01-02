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

#[test]
fn asset_names_match_the_target_platform_and_architecture() {
    use vlie_xtask_release::release::platforms::{PLATFORMS, Platform, linux_packages};

    let version = "2.3.4-beta";
    for platform in &PLATFORMS {
        assert_eq!(Platform::find(platform.name).unwrap(), platform);
        let prefix = format!("vlie-{version}-{}", platform.name);
        if platform.name.starts_with("win32") {
            assert_eq!(platform.archive(version), format!("{prefix}.zip"));
            assert_eq!(platform.binaries(), ["vlie.exe", "vlied.exe"]);
        } else {
            assert_eq!(platform.archive(version), format!("{prefix}.tar.gz"));
            assert_eq!(platform.binaries(), ["vlie", "vlied"]);
        }
        assert_eq!(platform.inventory(version), format!("{prefix}.cdx.json"));
        let vsix = format!("vlie-{version}-{}.vsix", platform.vsix);
        assert_eq!(platform.vsix_package(version), vsix);
        assert_eq!(platform.vsix_inventory(version), format!("{vsix}.cdx.json"));
        assert_eq!(platform.signing(), format!("{}.signing", platform.name));
        assert_eq!(platform.is_macos(), platform.name.starts_with("darwin-"));
    }
    assert!(Platform::find("linux-riscv64").is_err());
    assert_eq!(
        linux_packages(version),
        [
            "vlie-2.3.4-beta-linux-x64.deb",
            "vlie-2.3.4-beta-linux-x64.rpm",
            "vlie-2.3.4-beta-linux-arm64.deb",
            "vlie-2.3.4-beta-linux-arm64.rpm",
        ]
    );
}

#[test]
fn each_stage_requires_exactly_the_assets_of_its_kind() {
    use vlie_xtask_release::release::platforms::AssetKind;

    let version = "0.2.0-alpha";
    for (kind, count) in [
        (AssetKind::Archives, 8),
        (AssetKind::Vsix, 8),
        (AssetKind::Packages, 12),
        (AssetKind::Inventories, 16),
        (AssetKind::Signing, 8),
    ] {
        let expected = kind.names(version);
        assert_eq!(expected.len(), count);
        assert!(expected.is_sorted());
        assert!(expected.iter().all(|name| {
            kind.extensions()
                .iter()
                .any(|extension| name.ends_with(extension))
        }));
        kind.validate(version, &expected).unwrap();
        let missing = &expected[..count - 1];
        assert!(kind.validate(version, missing).is_err());
        let mut extra = expected.clone();
        extra.push(format!("unexpected{}", kind.extensions()[0]));
        assert!(kind.validate(version, &extra).is_err());
        let mut duplicate = expected.clone();
        duplicate[0] = expected[1].clone();
        assert!(kind.validate(version, &duplicate).is_err());
        let mut shuffled = expected;
        shuffled.reverse();
        kind.validate(version, &shuffled).unwrap();
    }
}
