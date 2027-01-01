// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::effective::*;
    use vlie_sync_maven::tree::{extract_unresolvable_full_coordinates, FullCoordKey};

    #[test]
    fn artifact_ranges_compare_numeric_components_and_qualifiers() {
        assert!(matches_dependency_version("1.8", "[1.0,2.0)"));
        assert!(matches_dependency_version("2.0", "[2.0.0,3)"));
        assert!(matches_dependency_version("2.0-beta", "[1.0,2.0)"));
        assert!(!matches_dependency_version("2.0-rc1", "[2,3)"));
        assert!(!matches_dependency_version("8", "[1.7,1.9)"));
        assert!(!matches_dependency_version("2.0", "[1.0,2.0)"));
    }

    #[test]
    fn snapshot_versions_require_a_timestamp_and_build_number() {
        let requested = "3.0-rc0-SNAPSHOT";
        assert!(matches_dependency_version(
            "3.0-rc0-20260918.134801-1",
            requested
        ));
        for version in [
            "3.0-rc0-1",
            "3.0-rc0-20260918.134801",
            "3.0-rc0-20260918.134801-1-2",
        ] {
            assert!(!matches_dependency_version(version, requested), "{version}");
        }
    }

    #[test]
    fn unresolvable_coordinate_extraction_retains_version_and_classifier() {
        let maven_output = "\
[INFO] --- dependency:3.6.1:list (default-cli) @ m0 ---
[ERROR] Failed on project m0: Could not resolve dependencies for project vlie.synthetic:m0:jar:0
[ERROR] \tg:a:jar:1 was not found in https://repo.maven.apache.org/maven2
[ERROR] dependency: org.slf4j:slf4j-api:jar:tests:3.0.0-rc0-SNAPSHOT (test)
[ERROR] Failed on project m1: Could not resolve dependencies for project vlie.synthetic:m1:jar:0
[ERROR] Could not find artifact g:b:jar:1
";
        let children = extract_unresolvable_full_coordinates(maven_output);
        let bad = &children[&0];
        assert!(!bad.iter().any(|c| c.artifact == "b"));
        assert!(children[&1].iter().any(|c| c.artifact == "b"));
        assert!(bad.contains(&FullCoordKey {
            kind: "jar".into(),
            group: "g".into(),
            artifact: "a".into(),
            classifier: None,
            version: "1".into(),
        }));
        assert!(!bad.contains(&FullCoordKey {
            kind: "jar".into(),
            group: "g".into(),
            artifact: "a".into(),
            classifier: None,
            version: "2".into(),
        }));
        assert!(bad.contains(&FullCoordKey {
            kind: "jar".into(),
            group: "org.slf4j".into(),
            artifact: "slf4j-api".into(),
            classifier: Some("tests".into()),
            version: "3.0.0-rc0-SNAPSHOT".into(),
        }));
    }
}
