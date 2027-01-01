// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask::ci::fuzz::*;
    use vlie_xtask_core::workspace::workspace_root;

    #[test]
    fn only_the_message_of_cargo_fuzz_is_a_failure() {
        assert!(reports_failure(
            b"MERGE-OUTER: 3 files\nFailed to minimize corpus: exit status: 77\n"
        ));
        assert!(!reports_failure(
            b"MERGE-OUTER: 3 files\nINFO: Failed to minimize corpus is a message\n"
        ));
        assert!(!reports_failure(b""));
    }

    /// A target without seeds would start each night from nothing.
    #[test]
    fn every_target_finds_its_seeds_in_this_repository() {
        let root = workspace_root().unwrap();
        for target in [
            "java_parser",
            "kotlin_parser",
            "class_reader",
            "kotlin_library",
            "archive_reader",
            "starlark_source",
            "project_files",
            "full_pipeline",
            "extension_manifest",
        ] {
            assert!(!seeds(&root, target).unwrap().is_empty(), "{target}");
        }
        assert!(seeds(&root, "unknown").is_err());
    }
}
