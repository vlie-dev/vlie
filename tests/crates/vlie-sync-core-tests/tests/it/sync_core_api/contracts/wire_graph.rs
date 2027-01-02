// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_core::nested::wire::graph::{combine_maven_scope, is_excluded};

    /// REQ-9759: an exclusion names a group and an artifact, and `*` stands for
    /// every one.
    #[test]
    fn an_exclusion_matches_by_group_and_artifact_or_wildcard() {
        let of = |group: &str, artifact: &str| vec![(group.to_string(), artifact.to_string())];
        assert!(is_excluded(Some("g"), "a", &of("g", "a")));
        assert!(is_excluded(Some("g"), "a", &of("g", "*")));
        assert!(is_excluded(None, "a", &of("*", "*")));
        assert!(!is_excluded(Some("h"), "a", &of("g", "*")));
        assert!(!is_excluded(None, "a", &of("g", "a")));
    }

    #[test]
    fn a_transitive_dependency_takes_the_narrower_scope() {
        assert_eq!(combine_maven_scope("compile", "compile"), Some("compile"));
        assert_eq!(combine_maven_scope("compile", "runtime"), Some("runtime"));
        assert_eq!(combine_maven_scope("test", "compile"), Some("test"));
        assert_eq!(combine_maven_scope("compile", "test"), None);
        assert_eq!(combine_maven_scope("compile", "provided"), None);
        for parent in ["provided", "runtime", "test"] {
            for child in ["compile", "runtime"] {
                assert_eq!(combine_maven_scope(parent, child), Some(parent));
            }
        }
        for parent in [
            "compile", "provided", "runtime", "test", "system", "import", "unknown",
        ] {
            for child in ["test", "provided", "system", "import", "unknown"] {
                assert_eq!(combine_maven_scope(parent, child), None, "{parent}/{child}");
            }
        }
        assert_eq!(combine_maven_scope("system", "compile"), None);
    }
}
