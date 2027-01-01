// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_xtask::ci::coverage::measure::*;
    use vlie_xtask_core::workspace::workspace_root;
    use vlie_xtask_verify::verify::coverage_plan::Plan;

    #[test]
    fn companion_tests_count_toward_their_package() {
        use vlie_xtask_verify::verify::coverage_plan::{CrateInfo, Mode};
        let plan = Plan {
            commit: String::new(),
            tree: String::new(),
            mode: Mode::Changed,
            jobs: Vec::new(),
            crates: BTreeMap::from([
                ("owner".to_owned(), CrateInfo::default()),
                (
                    "owner-tests".to_owned(),
                    CrateInfo {
                        test_crate: true,
                        integration_targets: vec!["it".to_owned()],
                        ..CrateInfo::default()
                    },
                ),
            ]),
        };
        let crates = ["owner".to_owned(), "owner-tests".to_owned()];
        let junit = r#"<testsuites tests="3" time="1"><testsuite name="owner-tests::it">
            <testcase name="a" time="0.25"/><testcase name="b" time="0.5"/>
            <testcase name="c" time="0"><skipped/></testcase>
            </testsuite></testsuites>"#;
        let counts = unit_times(junit, &plan, &crates).expect("the test results");
        assert_eq!(counts["owner"], (0, 0.0, 0));
        assert_eq!(counts["owner-tests"], (2, 0.75, 2));
        let wrong = junit.replace("owner-tests::it", "different::it");
        assert!(unit_times(&wrong, &plan, &crates).is_err());
    }

    #[test]
    fn the_times_are_read_from_the_head_of_the_results() {
        let junit = "<?xml version=\"1.0\"?>\n<testsuites name=\"nextest-run\" tests=\"12\" \
                     failures=\"0\" time=\"3.25\">\n<testsuite tests=\"1\" time=\"9\"/>\n</testsuites>";
        assert_eq!(times(junit).expect("times"), (12, 3.25));
        assert!(times("<testsuite/>").is_err());
    }

    #[test]
    fn missing_results_are_only_right_for_a_crate_without_tests() {
        let folder = tempfile::tempdir().expect("a folder");
        let junit = folder.path().join("junit.xml");
        let plan = Plan {
            commit: String::new(),
            tree: String::new(),
            mode: vlie_xtask_verify::verify::coverage_plan::Mode::Changed,
            jobs: Vec::new(),
            crates: BTreeMap::from([(
                "a".to_owned(),
                vlie_xtask_verify::verify::coverage_plan::CrateInfo::default(),
            )]),
        };
        let crates = ["a".to_owned()];
        let required = BTreeSet::from(["a".to_owned()]);
        let optional = BTreeSet::new();
        assert_eq!(
            read_unit_times(&junit, &plan, &crates, &optional).expect("none")["a"],
            (0, 0.0, 0)
        );
        assert!(read_unit_times(&junit, &plan, &crates, &required).is_err());
        std::fs::write(&junit, "<testsuites tests=\"0\" time=\"0.1\"></testsuites>")
            .expect("a file");
        assert!(read_unit_times(&junit, &plan, &crates, &required).is_err());
        assert!(read_unit_times(&junit, &plan, &crates, &optional).is_ok());
    }

    #[test]
    fn the_results_are_where_the_nextest_configuration_puts_them() {
        let root = workspace_root().expect("the root");
        let path = junit_path(&root).expect("a path");
        assert_eq!(path, root.join("target/nextest/coverage/junit.xml"));
        let crates = ["vlie-xtask-tests".to_owned()];
        let filter = "package(=vlie-xtask-tests)";
        let listing = nextest_list(&root, &crates);
        let list_args: Vec<_> = listing.get_args().collect();
        assert!(
            list_args
                .windows(2)
                .any(|pair| pair[0] == "-p" && pair[1] == crates[0].as_str())
        );
        assert!(
            !list_args.iter().any(|arg| *arg == "--workspace"
                || *arg == "--filterset"
                || *arg == "--archive-file")
        );
        let mut command = nextest(&root, &crates, filter);
        let arguments: Vec<_> = command.get_args().collect();
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair[0] == "-p" && pair[1] == crates[0].as_str())
        );
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair[0] == "--filterset" && pair[1] == filter)
        );
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "VLIE_TEST_EXACT_BUILD"
                    && value == Some(std::ffi::OsStr::new("1")))
        );
        let path = root.join("target/debug/xtask-test-stub");
        test_program_environment(
            &mut command,
            &BTreeMap::from([("xtask-test-stub".to_owned(), path.clone())]),
        );
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "CARGO_BIN_EXE_xtask-test-stub"
                    && value == Some(path.as_os_str()))
        );
    }
}
