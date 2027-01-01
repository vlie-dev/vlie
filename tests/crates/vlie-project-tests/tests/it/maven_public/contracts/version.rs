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
