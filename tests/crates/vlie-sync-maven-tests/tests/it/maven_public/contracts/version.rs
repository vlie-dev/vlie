// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::version::*;

    #[test]
    fn artifact_components_compare_as_numbers_of_any_length() {
        assert!(artifact_in_range("1.00012.0", "[1.12]"));
        assert!(artifact_in_range("1.18446744073709551616", "(1.9,2)"));
    }

    #[test]
    fn artifact_ranges_include_prereleases_in_maven_order() {
        assert!(artifact_in_range("2.0-rc2", "[2.0-beta,2.0-rc10)"));
        assert!(!artifact_in_range("2.0-SNAPSHOT", "[2.0,3)"));
        assert!(artifact_in_range("2.0.Final", "[2]"));
        assert!(artifact_in_range("2.0-sp1", "(2.0,3)"));
    }
}

#[test]
fn maven_unit_version_ranges_handle_union_and_endpoint_boundaries() {
    use vlie_sync_maven::version::artifact_in_range;

    for (version, expected) in [("1", true), ("1.1", false), ("2", false), ("2.1", true)] {
        assert_eq!(
            artifact_in_range(version, "(,1],(2,)"),
            expected,
            "{version}"
        );
    }
    assert!(artifact_in_range("1.0-final", "[1]"));
    assert!(!artifact_in_range("1.0-sp1", "[1]"));
    assert!(!artifact_in_range("1", "[1,2"));
    assert!(!artifact_in_range("1", "(1,1)"));
    assert!(artifact_in_range("3.0", " 3 "));
}
